//! A queue of SFTP transfers, one at a time, that resume from the byte where
//! they stopped.
//!
//! Each file is copied into `<name>.part` beside its destination and renamed
//! once complete; a later attempt of the same job starts from the size of
//! that part, unless the source changed in between.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, UNIX_EPOCH};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeekExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use crate::sftp::{self, Sftp, Stamp};
use crate::{Error, Link, SftpRefusal};

pub const PART_SUFFIX: &str = ".part";
const CHUNK: usize = 256 * 1024;
/// Automatic attempts after a network failure, before the job fails and
/// waits for the user to retry it.
const MAX_ATTEMPTS: u32 = 10;
const MAX_DELAY: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Upload,
    Download,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub direction: Direction,
    pub local: PathBuf,
    pub remote: String,
}

impl Request {
    pub fn name(&self) -> &str {
        match self.direction {
            Direction::Upload => self.local.file_name().and_then(|name| name.to_str()).unwrap_or("?"),
            Direction::Download => sftp::file_name(&self.remote),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobState {
    Waiting,
    Running,
    /// Waiting to try again after a network failure.
    Retrying {
        attempt: u32,
        error: Problem,
    },
    Done,
    Failed(Problem),
    Cancelled,
}

/// Why an attempt failed, with its data, so the app words it in the
/// language of its interface; `Display` is the English text.
#[derive(Debug, Clone, thiserror::Error)]
pub enum Problem {
    #[error("{0} does not exist on the server")]
    Missing(String),
    #[error("{done} of {total} bytes received")]
    Incomplete { done: u64, total: u64 },
    #[error("the local file changed while it was sent ({done} of {total} bytes)")]
    LocalChanged { done: u64, total: u64 },
    #[error("SFTP: the server refused ({0:?})")]
    Refused(SftpRefusal),
    /// The SSH error itself, so a reconnect that times out or is refused
    /// reads in the interface language; shared because it is not `Clone`.
    #[error("{0}")]
    Ssh(Arc<Error>),
    /// An error of the local or remote disk, as the system words it.
    #[error("{0}")]
    Other(String),
}

/// Two SSH errors are the same failure only when they are the same value:
/// `Error` holds library errors with no equality.
impl PartialEq for Problem {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Problem::Missing(a), Problem::Missing(b)) => a == b,
            (Problem::Incomplete { done, total }, Problem::Incomplete { done: d, total: t })
            | (Problem::LocalChanged { done, total }, Problem::LocalChanged { done: d, total: t }) => {
                (done, total) == (d, t)
            }
            (Problem::Refused(a), Problem::Refused(b)) => a == b,
            (Problem::Ssh(a), Problem::Ssh(b)) => Arc::ptr_eq(a, b),
            (Problem::Other(a), Problem::Other(b)) => a == b,
            _ => false,
        }
    }
}

impl Eq for Problem {}

impl JobState {
    pub fn is_finished(&self) -> bool {
        matches!(self, JobState::Done | JobState::Failed(_) | JobState::Cancelled)
    }
}

/// Where a job writes its file until it is complete.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Local(PathBuf),
    Remote(String),
}

impl std::fmt::Display for Part {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Part::Local(path) => write!(f, "{}", path.display()),
            Part::Remote(path) => f.write_str(path),
        }
    }
}

impl Request {
    pub fn part(&self) -> Part {
        match self.direction {
            Direction::Download => Part::Local(local_part(&self.local)),
            Direction::Upload => Part::Remote(format!("{}{PART_SUFFIX}", self.remote)),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Job {
    pub id: u64,
    pub request: Request,
    pub state: JobState,
    pub done: u64,
    pub total: Option<u64>,
    /// The byte the last attempt started from, when it was not the first.
    pub resumed_from: Option<u64>,
    /// The source as the first attempt saw it; a part copied from a
    /// different source is discarded.
    source: Option<Stamp>,
    cancel: Arc<AtomicBool>,
}

impl Job {
    /// The part a failed or cancelled job leaves for a retry. Only an
    /// attempt that got as far as truncating it owns it: before that, a
    /// file of that name is someone else's.
    pub fn left_part(&self) -> Option<Part> {
        let stopped = matches!(self.state, JobState::Failed(_) | JobState::Cancelled);
        (stopped && self.source.is_some()).then(|| self.request.part())
    }
}

/// The jobs and their states, without I/O.
#[derive(Default)]
pub struct Queue {
    jobs: Vec<Job>,
    next_id: u64,
}

impl Queue {
    pub fn push(&mut self, request: Request) -> u64 {
        self.next_id += 1;
        self.jobs.push(Job {
            id: self.next_id,
            request,
            state: JobState::Waiting,
            done: 0,
            total: None,
            resumed_from: None,
            source: None,
            cancel: Arc::new(AtomicBool::new(false)),
        });
        self.next_id
    }

    pub fn jobs(&self) -> &[Job] {
        &self.jobs
    }

    fn get(&mut self, id: u64) -> Option<&mut Job> {
        self.jobs.iter_mut().find(|job| job.id == id)
    }

    /// Marks the oldest waiting job as running and returns it.
    pub fn start_next(&mut self) -> Option<Job> {
        let job = self.jobs.iter_mut().find(|job| job.state == JobState::Waiting)?;
        job.state = JobState::Running;
        Some(job.clone())
    }

    pub fn set_state(&mut self, id: u64, state: JobState) {
        if let Some(job) = self.get(id)
            && !job.state.is_finished()
        {
            job.state = state;
        }
    }

    /// A state from the worker for the attempt `cancel` belongs to; ignored
    /// once the user cancelled or retried the job in between.
    fn report(&mut self, id: u64, cancel: &Arc<AtomicBool>, state: JobState) {
        if self.get(id).is_some_and(|job| Arc::ptr_eq(&job.cancel, cancel)) {
            self.set_state(id, state);
        }
    }

    pub fn progress(&mut self, id: u64, done: u64, total: u64) {
        if let Some(job) = self.get(id) {
            job.done = done;
            job.total = Some(total);
        }
    }

    fn started(&mut self, id: u64, offset: u64, source: Stamp) {
        if let Some(job) = self.get(id) {
            job.resumed_from = (offset > 0).then_some(offset);
            job.source = Some(source);
            job.done = offset;
            job.total = Some(source.size);
        }
    }

    /// Stops a job that has not finished; the running one stops at its next
    /// chunk and keeps its part for a retry.
    pub fn cancel(&mut self, id: u64) {
        if let Some(job) = self.get(id)
            && !job.state.is_finished()
        {
            job.cancel.store(true, Ordering::Relaxed);
            job.state = JobState::Cancelled;
        }
    }

    /// Puts a failed or cancelled job back in line.
    pub fn retry(&mut self, id: u64) {
        if let Some(job) = self.get(id)
            && matches!(job.state, JobState::Failed(_) | JobState::Cancelled)
        {
            job.cancel = Arc::new(AtomicBool::new(false));
            job.state = JobState::Waiting;
        }
    }

    /// Takes the finished jobs off the list and returns the parts they
    /// leave, which no retry will use any more, with the id of their job.
    pub fn clear_finished(&mut self) -> Vec<(u64, Part)> {
        self.take(|_| true)
    }

    /// Takes one finished job off the list, as [`Queue::clear_finished`];
    /// one still to run stays.
    pub fn remove(&mut self, id: u64) -> Vec<(u64, Part)> {
        self.take(|job| job.id == id)
    }

    fn take(&mut self, chosen: impl Fn(&Job) -> bool) -> Vec<(u64, Part)> {
        let (taken, kept): (Vec<Job>, Vec<Job>) = std::mem::take(&mut self.jobs)
            .into_iter()
            .partition(|job| job.state.is_finished() && chosen(job));
        self.jobs = kept;
        // A job left in the list to the same destination still resumes
        // from that part.
        let in_use: Vec<Part> = self
            .jobs
            .iter()
            .filter(|job| job.state != JobState::Done)
            .map(|job| job.request.part())
            .collect();
        let mut parts: Vec<(u64, Part)> = Vec::new();
        for job in taken {
            if let Some(part) = job.left_part()
                && !in_use.contains(&part)
                && !parts.iter().any(|(_, seen)| *seen == part)
            {
                parts.push((job.id, part));
            }
        }
        parts
    }
}

/// Where a copy should start: the size of the part already there, when an
/// earlier attempt of the same job wrote it from the same source. A part
/// found by the first attempt may hold another file, or an older version of
/// this one, so it is overwritten from the start.
pub fn resume_offset(part: Option<u64>, source: Stamp, first_seen: Option<Stamp>) -> u64 {
    match (part, first_seen) {
        (Some(len), Some(first)) if first == source && len <= source.size => len,
        _ => 0,
    }
}

#[derive(Debug)]
pub enum CopyError {
    Cancelled,
    Read(std::io::Error),
    Write(std::io::Error),
}

/// Copies `reader` into `writer` until the end, counting from `done`. Both
/// must already be positioned at `done`.
pub async fn copy(
    reader: &mut (impl AsyncRead + Unpin),
    writer: &mut (impl AsyncWrite + Unpin),
    mut done: u64,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64),
) -> Result<u64, CopyError> {
    let mut buffer = vec![0; CHUNK];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(CopyError::Cancelled);
        }
        let read = reader.read(&mut buffer).await.map_err(CopyError::Read)?;
        if read == 0 {
            return Ok(done);
        }
        writer.write_all(&buffer[..read]).await.map_err(CopyError::Write)?;
        done += read as u64;
        progress(done);
    }
}

/// Why an attempt ended without the file.
enum Failure {
    Cancelled,
    /// Network trouble: another attempt may work.
    Retry(Problem),
    Fatal(Problem),
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        let retryable = error.is_retryable();
        let problem = match error.sftp_refusal() {
            Some(refusal) => Problem::Refused(refusal),
            None => Problem::Ssh(Arc::new(error)),
        };
        if retryable { Failure::Retry(problem) } else { Failure::Fatal(problem) }
    }
}

/// A local file error is the user's to fix; a remote one usually means the
/// channel is gone.
fn local(error: std::io::Error) -> Failure {
    Failure::Fatal(Problem::Other(error.to_string()))
}

fn remote(error: std::io::Error) -> Failure {
    Failure::Retry(Problem::Other(error.to_string()))
}

impl From<CopyError> for Failure {
    fn from(error: CopyError) -> Self {
        match error {
            CopyError::Cancelled => Failure::Cancelled,
            CopyError::Read(error) | CopyError::Write(error) => remote(error),
        }
    }
}

fn local_part(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(PART_SUFFIX);
    PathBuf::from(name)
}

fn local_stamp(metadata: &std::fs::Metadata) -> Stamp {
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .and_then(|elapsed| u32::try_from(elapsed.as_secs()).ok());
    Stamp { size: metadata.len(), modified }
}

struct Shared {
    queue: Mutex<Queue>,
    wake: Notify,
    /// The id of the job whose attempt runs, 0 between attempts.
    copying: AtomicU64,
    on_change: Box<dyn Fn() + Send + Sync>,
}

impl Shared {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn update(&self, change: impl FnOnce(&mut Queue)) {
        change(&mut self.queue());
        (self.on_change)();
    }
}

/// The transfer queue of a session, worked by one task on the session's
/// connection. Dropping it stops the task; the running file keeps its part.
pub struct Transfers {
    shared: Arc<Shared>,
    worker: JoinHandle<()>,
    link: Arc<Link>,
    runtime: tokio::runtime::Handle,
}

impl Transfers {
    /// `on_change` runs after every change of state or progress.
    pub fn start(
        link: Arc<Link>,
        runtime: &tokio::runtime::Handle,
        on_change: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let shared = Arc::new(Shared {
            queue: Mutex::new(Queue::default()),
            wake: Notify::new(),
            copying: AtomicU64::new(0),
            on_change: Box::new(on_change),
        });
        let worker = runtime.spawn(work(Arc::clone(&link), Arc::clone(&shared)));
        Self { shared, worker, link, runtime: runtime.clone() }
    }

    pub fn push(&self, request: Request) -> u64 {
        let mut id = 0;
        self.shared.update(|queue| id = queue.push(request));
        self.shared.wake.notify_one();
        id
    }

    pub fn jobs(&self) -> Vec<Job> {
        self.shared.queue().jobs().to_vec()
    }

    pub fn cancel(&self, id: u64) {
        self.shared.update(|queue| queue.cancel(id));
    }

    pub fn retry(&self, id: u64) {
        self.shared.update(|queue| queue.retry(id));
        self.shared.wake.notify_one();
    }

    /// Takes the finished jobs off the list and deletes the parts that
    /// failed or cancelled ones left, here or on the server.
    pub fn clear_finished(&self) {
        let mut parts = Vec::new();
        self.shared.update(|queue| parts = queue.clear_finished());
        self.discard(parts);
    }

    /// Takes a finished job off the list and deletes the part it left.
    pub fn remove(&self, id: u64) {
        let mut parts = Vec::new();
        self.shared.update(|queue| parts = queue.remove(id));
        self.discard(parts);
    }

    fn discard(&self, parts: Vec<(u64, Part)>) {
        if parts.is_empty() {
            return;
        }
        let (link, shared) = (Arc::clone(&self.link), Arc::clone(&self.shared));
        self.runtime.spawn(async move {
            // A job cancelled in the middle of a chunk writes its part until
            // the chunk ends, and Windows refuses to delete an open file.
            while parts.iter().any(|(id, _)| *id == shared.copying.load(Ordering::Relaxed)) {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            let mut session = None;
            for (_, part) in parts {
                let result = match &part {
                    Part::Local(path) => {
                        tokio::fs::remove_file(path).await.map_err(|error| error.to_string())
                    }
                    Part::Remote(path) => match open(&link, &mut session).await {
                        Ok(sftp) => sftp.remove(path).await.map_err(|error| error.to_string()),
                        Err(error) => Err(error.to_string()),
                    },
                };
                // A part that stays only takes room; the user may have
                // deleted it already.
                if let Err(error) = result {
                    log::warn!("{part} was not deleted: {error}");
                }
            }
        });
    }
}

impl Drop for Transfers {
    fn drop(&mut self) {
        self.worker.abort();
    }
}

async fn work(link: Arc<Link>, shared: Arc<Shared>) {
    let mut session: Option<Arc<Sftp>> = None;
    loop {
        let Some(job) = shared.queue().start_next() else {
            shared.wake.notified().await;
            continue;
        };
        (shared.on_change)();
        shared.copying.store(job.id, Ordering::Relaxed);
        let mut attempt = 0;
        let state = loop {
            attempt += 1;
            let result = match open(&link, &mut session).await {
                Ok(sftp) => run(&sftp, &job, &shared).await,
                Err(error) => Err(error.into()),
            };
            match result {
                Ok(()) => break JobState::Done,
                Err(Failure::Cancelled) => break JobState::Cancelled,
                Err(Failure::Fatal(error)) => break JobState::Failed(error),
                Err(Failure::Retry(error)) => {
                    session = None;
                    if attempt >= MAX_ATTEMPTS {
                        break JobState::Failed(error);
                    }
                    shared.update(|queue| {
                        queue.report(job.id, &job.cancel, JobState::Retrying { attempt, error })
                    });
                    if !wait_or_cancel(backoff(attempt), &job.cancel).await {
                        break JobState::Cancelled;
                    }
                    shared.update(|queue| queue.report(job.id, &job.cancel, JobState::Running));
                }
            }
        };
        shared.copying.store(0, Ordering::Relaxed);
        shared.update(|queue| queue.report(job.id, &job.cancel, state));
    }
}

/// 1, 2, 4… seconds up to [`MAX_DELAY`].
fn backoff(attempt: u32) -> Duration {
    Duration::from_secs(1u64 << attempt.saturating_sub(1).min(5)).min(MAX_DELAY)
}

/// `false` when the job was cancelled while waiting.
async fn wait_or_cancel(delay: Duration, cancel: &AtomicBool) -> bool {
    let step = Duration::from_millis(100);
    let mut waited = Duration::ZERO;
    while waited < delay {
        if cancel.load(Ordering::Relaxed) {
            return false;
        }
        tokio::time::sleep(step).await;
        waited += step;
    }
    !cancel.load(Ordering::Relaxed)
}

async fn open(link: &Link, session: &mut Option<Arc<Sftp>>) -> Result<Arc<Sftp>, Error> {
    if let Some(sftp) = session {
        return Ok(Arc::clone(sftp));
    }
    let sftp = Arc::new(link.connection().await?.sftp().await?);
    *session = Some(Arc::clone(&sftp));
    Ok(sftp)
}

async fn run(sftp: &Sftp, job: &Job, shared: &Shared) -> Result<(), Failure> {
    // The first attempt's view of the source, kept across attempts.
    let first_seen = shared.queue().jobs().iter().find(|item| item.id == job.id).and_then(|item| item.source);
    let progress = |done: u64, total: u64| shared.update(|queue| queue.progress(job.id, done, total));
    match job.request.direction {
        Direction::Download => download(sftp, job, first_seen, shared, progress).await,
        Direction::Upload => upload(sftp, job, first_seen, shared, progress).await,
    }
}

async fn download(
    sftp: &Sftp,
    job: &Job,
    first_seen: Option<Stamp>,
    shared: &Shared,
    progress: impl Fn(u64, u64),
) -> Result<(), Failure> {
    let request = &job.request;
    let source = sftp
        .stamp(&request.remote)
        .await?
        .ok_or_else(|| Failure::Fatal(Problem::Missing(request.remote.clone())))?;
    if let Some(parent) = request.local.parent() {
        tokio::fs::create_dir_all(parent).await.map_err(local)?;
    }
    let part = local_part(&request.local);
    let existing = tokio::fs::metadata(&part).await.ok().map(|metadata| metadata.len());
    let offset = resume_offset(existing, source, first_seen);

    // A log still being written grows past the stat; the copy stops at the
    // size seen there, or it would never match and every retry would
    // start over.
    let mut reader = sftp.open_read(&request.remote, offset).await?.take(source.size - offset);
    let mut writer = tokio::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(&part)
        .await
        .map_err(local)?;
    // Drops whatever lies past the offset; at 0, a part left by another job.
    writer.set_len(offset).await.map_err(local)?;
    writer.seek(std::io::SeekFrom::Start(offset)).await.map_err(local)?;
    // Recorded only now that the part holds nothing but this job's bytes:
    // a retry trusts the part of an attempt that got this far.
    shared.update(|queue| queue.started(job.id, offset, source));
    let copied =
        copy(&mut reader, &mut writer, offset, &job.cancel, |done| progress(done, source.size)).await;
    // What reached the file is kept for the next attempt.
    writer.flush().await.map_err(local)?;
    writer.sync_all().await.map_err(local)?;
    drop(writer);
    let done = copied?;
    if done != source.size {
        return Err(Failure::Retry(Problem::Incomplete { done, total: source.size }));
    }
    // Windows refuses to rename over an existing file.
    if cfg!(windows) && tokio::fs::metadata(&request.local).await.is_ok() {
        tokio::fs::remove_file(&request.local).await.map_err(local)?;
    }
    tokio::fs::rename(&part, &request.local).await.map_err(local)
}

async fn upload(
    sftp: &Sftp,
    job: &Job,
    first_seen: Option<Stamp>,
    shared: &Shared,
    progress: impl Fn(u64, u64),
) -> Result<(), Failure> {
    let request = &job.request;
    let metadata = tokio::fs::metadata(&request.local).await.map_err(local)?;
    let source = local_stamp(&metadata);
    sftp.mkdir_all(&sftp::parent(&request.remote)).await?;
    let part = format!("{}{PART_SUFFIX}", request.remote);
    let existing = sftp.stamp(&part).await?.map(|stamp| stamp.size);
    let offset = resume_offset(existing, source, first_seen);

    let mut reader = tokio::fs::File::open(&request.local).await.map_err(local)?;
    reader.seek(std::io::SeekFrom::Start(offset)).await.map_err(local)?;
    let mut writer = sftp.open_write(&part, offset).await?;
    // After the part is truncated at 0, as for the download.
    shared.update(|queue| queue.started(job.id, offset, source));
    let done = copy(&mut reader, &mut writer, offset, &job.cancel, |done| progress(done, source.size)).await;
    let done = match done {
        Ok(done) => done,
        Err(CopyError::Read(error)) => return Err(local(error)),
        Err(error) => return Err(error.into()),
    };
    // Waits for the server to confirm every write.
    writer.shutdown().await.map_err(remote)?;
    if done != source.size {
        return Err(Failure::Fatal(Problem::LocalChanged { done, total: source.size }));
    }
    sftp.replace(&part, &request.remote).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::pin::Pin;
    use std::task::{Context, Poll};

    use super::*;

    fn request(name: &str) -> Request {
        Request { direction: Direction::Download, local: PathBuf::from(name), remote: format!("/tmp/{name}") }
    }

    #[test]
    fn queue_runs_jobs_in_order_and_retries_failed_ones() {
        let mut queue = Queue::default();
        let first = queue.push(request("a"));
        let second = queue.push(request("b"));
        assert_eq!(queue.start_next().unwrap().id, first);
        // One job at a time: the second waits until the first ends.
        queue.set_state(first, JobState::Failed(Problem::Other("rede".into())));
        assert_eq!(queue.start_next().unwrap().id, second);
        assert!(queue.start_next().is_none());

        queue.retry(first);
        assert_eq!(queue.jobs()[0].state, JobState::Waiting);
        assert_eq!(queue.start_next().unwrap().id, first);
        queue.set_state(first, JobState::Done);
        // A finished job is not retried or cancelled.
        queue.retry(first);
        queue.cancel(first);
        assert_eq!(queue.jobs()[0].state, JobState::Done);

        queue.clear_finished();
        assert_eq!(queue.jobs().len(), 1);
        assert_eq!(queue.jobs()[0].id, second);
    }

    #[test]
    fn an_ssh_failure_keeps_its_variant() {
        let Failure::Retry(Problem::Ssh(error)) = Failure::from(Error::Timeout("10.0.0.1:22".into())) else {
            panic!("a timeout is retried with the SSH error itself");
        };
        assert!(matches!(*error, Error::Timeout(ref address) if address == "10.0.0.1:22"));
        let refused = Error::AuthFailed { user: "ops".into(), tried: Vec::new() };
        assert!(matches!(Failure::from(refused), Failure::Fatal(Problem::Ssh(_))));
    }

    #[test]
    fn remove_takes_only_a_finished_job() {
        let mut queue = Queue::default();
        let request = |name: &str| Request {
            direction: Direction::Download,
            local: PathBuf::from(name),
            remote: format!("/{name}"),
        };
        let (first, second) = (queue.push(request("a")), queue.push(request("b")));
        queue.cancel(first);
        queue.remove(first);
        queue.remove(second);
        assert_eq!(queue.jobs().iter().map(|job| job.id).collect::<Vec<_>>(), [second]);
    }

    #[test]
    fn removing_a_stopped_job_gives_back_the_part_it_wrote() {
        let mut queue = Queue::default();
        let stamp = Stamp { size: 10, modified: Some(1) };
        let upload =
            Request { direction: Direction::Upload, local: PathBuf::from("a"), remote: "/srv/a".into() };
        let (started, never, again, done) = (
            queue.push(request("a")),
            queue.push(request("b")),
            queue.push(upload.clone()),
            queue.push(request("c")),
        );
        for id in [started, again, done] {
            queue.start_next();
            queue.started(id, 0, stamp);
        }
        queue.set_state(started, JobState::Failed(Problem::Other("rede".into())));
        // Cancelled before its first attempt: a `b.part` is not its own.
        queue.cancel(never);
        queue.cancel(again);
        queue.set_state(done, JobState::Done);
        // The same upload queued again resumes from the part.
        let retried = queue.push(upload);

        let mut parts = queue.clear_finished();
        parts.sort_by_key(|(id, _)| *id);
        assert_eq!(parts, [(started, Part::Local(PathBuf::from("a.part")))]);
        assert_eq!(queue.jobs().iter().map(|job| job.id).collect::<Vec<_>>(), [retried]);

        queue.cancel(retried);
        assert_eq!(queue.remove(retried), [], "the retry never started");
    }

    #[test]
    fn cancel_flags_the_running_copy_and_retry_clears_it() {
        let mut queue = Queue::default();
        let id = queue.push(request("a"));
        let job = queue.start_next().unwrap();
        queue.cancel(id);
        assert!(job.cancel.load(Ordering::Relaxed));
        assert_eq!(queue.jobs()[0].state, JobState::Cancelled);
        // A late state from the worker does not undo the cancel.
        queue.set_state(id, JobState::Running);
        assert_eq!(queue.jobs()[0].state, JobState::Cancelled);

        queue.retry(id);
        // The cancelled attempt ending late does not touch the retry.
        queue.report(id, &job.cancel, JobState::Cancelled);
        assert_eq!(queue.jobs()[0].state, JobState::Waiting);
        let again = queue.start_next().unwrap();
        assert!(!again.cancel.load(Ordering::Relaxed));
    }

    #[test]
    fn resume_starts_at_the_part_unless_the_source_changed() {
        let source = Stamp { size: 1000, modified: Some(10) };
        assert_eq!(resume_offset(None, source, None), 0);
        assert_eq!(resume_offset(Some(400), source, Some(source)), 400);
        // A part the job did not write may be of another file or version.
        assert_eq!(resume_offset(Some(400), source, None), 0);
        // A part longer than the source belongs to another file.
        assert_eq!(resume_offset(Some(1001), source, Some(source)), 0);
        let edited = Stamp { size: 1000, modified: Some(11) };
        assert_eq!(resume_offset(Some(400), source, Some(edited)), 0);
    }

    #[test]
    fn backoff_doubles_up_to_the_limit() {
        let delays: Vec<u64> = (1..=8).map(|attempt| backoff(attempt).as_secs()).collect();
        assert_eq!(delays, [1, 2, 4, 8, 16, 30, 30, 30]);
    }

    /// Fails with a broken pipe after `limit` bytes, like a dropped link.
    struct Dropping {
        inner: Cursor<Vec<u8>>,
        limit: u64,
    }

    impl AsyncRead for Dropping {
        fn poll_read(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
            buf: &mut tokio::io::ReadBuf<'_>,
        ) -> Poll<std::io::Result<()>> {
            if self.inner.position() >= self.limit {
                return Poll::Ready(Err(std::io::ErrorKind::BrokenPipe.into()));
            }
            let room = (self.limit - self.inner.position()).min(1000) as usize;
            let mut limited = tokio::io::ReadBuf::new(buf.initialize_unfilled_to(room.min(buf.remaining())));
            std::task::ready!(Pin::new(&mut self.inner).poll_read(cx, &mut limited))?;
            let filled = limited.filled().len();
            buf.advance(filled);
            Poll::Ready(Ok(()))
        }
    }

    #[tokio::test]
    async fn interrupted_copy_resumes_from_the_byte_it_reached() {
        let source: Vec<u8> = (0..CHUNK as u32 * 3).map(|i| (i % 251) as u8).collect();
        let cancel = AtomicBool::new(false);

        let mut dropping = Dropping { inner: Cursor::new(source.clone()), limit: 300_000 };
        let mut part = Vec::new();
        let error = copy(&mut dropping, &mut part, 0, &cancel, |_| {}).await.unwrap_err();
        assert!(matches!(error, CopyError::Read(_)));
        assert_eq!(part.len(), 300_000);

        let stamp = Stamp { size: source.len() as u64, modified: None };
        let offset = resume_offset(Some(part.len() as u64), stamp, Some(stamp));
        let mut rest = Cursor::new(source.clone());
        rest.set_position(offset);
        let mut seen = Vec::new();
        let done = copy(&mut rest, &mut part, offset, &cancel, |done| seen.push(done)).await.unwrap();
        assert_eq!(done, source.len() as u64);
        assert_eq!(part, source);
        assert!(seen.first().is_some_and(|&first| first > offset));
    }

    #[tokio::test]
    async fn cancelled_copy_stops_before_the_next_chunk() {
        let cancel = AtomicBool::new(true);
        let mut output = Vec::new();
        let result = copy(&mut Cursor::new(vec![1; 10]), &mut output, 0, &cancel, |_| {}).await;
        assert!(matches!(result, Err(CopyError::Cancelled)));
        assert!(output.is_empty());
    }
}
