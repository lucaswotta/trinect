//! Run one command on several machines, or download the same file from
//! each: the danger check of the review and the result of each machine.
//! Nothing is sent before the review.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{Notify, Semaphore};
use tokio::task::JoinSet;
use trinect_ssh::ExecOutput;

use crate::i18n::t;

/// Machines that run at once in parallel; the others wait in line.
pub const MAX_PARALLEL: usize = 8;
/// A command that has not ended this long after the login fails, unless
/// the review sets another time.
pub const TIMEOUT: Duration = Duration::from_secs(120);
/// The files of one machine that have not arrived this long after the
/// login fail: a day of logs over a slow link takes longer than a command.
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// Words that stop a service, erase data or restart the machine.
const DANGER: &[&str] = &["sudo", "rm", "reboot", "shutdown", "halt", "poweroff", "dd"];
const SYSTEMCTL_DANGER: &[&str] = &["restart", "stop", "reboot", "poweroff"];

/// What may come right before a command: `\rm` skips an alias and a
/// backquote opens a command substitution.
fn separates(c: char) -> bool {
    c.is_whitespace() || matches!(c, ';' | '&' | '|' | '(' | '`' | '\\')
}

/// Each word that starts at a separator: where it starts, the word up to a
/// space or backquote, and its name without the folders of a path, as
/// `/usr/bin/rm` runs `rm`.
fn words(command: &str) -> impl Iterator<Item = (usize, &str, &str)> {
    command.char_indices().filter_map(move |(start, _)| {
        let at_word = start == 0 || command[..start].chars().next_back().is_some_and(separates);
        if !at_word {
            return None;
        }
        let word = command[start..].split(|c: char| c.is_whitespace() || c == '`').next().unwrap_or("");
        Some((start, word, word.rsplit('/').next().unwrap_or(word)))
    })
}

/// The dangerous words of `command`, in order and once each: a word of
/// `DANGER` or `mkfs`/`mkfs.x` standing alone as a command or argument, and
/// `systemctl restart`, `stop`, `reboot` or `poweroff`.
pub fn danger_words(command: &str) -> Vec<String> {
    let mut found: Vec<(usize, String)> = Vec::new();
    for (start, _, word) in words(command) {
        let mkfs = word == "mkfs"
            || word
                .strip_prefix("mkfs.")
                .is_some_and(|fs| !fs.is_empty() && fs.chars().all(|c| c.is_alphanumeric() || c == '_'));
        if DANGER.contains(&word) || mkfs {
            found.push((start, word.to_string()));
        }
    }
    for (start, _) in command.match_indices("systemctl") {
        let rest = &command[start + "systemctl".len()..];
        let verb = rest.trim_start();
        if verb.len() == rest.len() {
            continue;
        }
        let name: String = verb.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        if SYSTEMCTL_DANGER.contains(&name.as_str()) {
            let end = command.len() - verb.len() + name.len();
            found.push((start, command[start..end].to_string()));
        }
    }
    found.sort_by_key(|(start, _)| *start);
    let mut words: Vec<String> = Vec::new();
    for (_, word) in found {
        if !words.contains(&word) {
            words.push(word);
        }
    }
    words
}

/// `sudo` followed by a space: the review asks for its password.
pub fn has_sudo(command: &str) -> bool {
    words(command).any(|(start, word, name)| {
        name == "sudo" && command[start + word.len()..].starts_with(char::is_whitespace)
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    /// One machine at a time, in the order of the list.
    Serial,
    /// All at once, up to `limit`; a failure stops none of the others.
    Parallel,
}

#[derive(Debug, Clone, Copy)]
pub struct Plan {
    pub order: Order,
    pub stop_on_fail: bool,
    pub limit: usize,
    pub timeout: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The command ended with this status, or without one.
    Exit(Option<u32>),
    /// The login did not happen; the text says why.
    Connect,
    Timeout,
    /// Stopped by the user while it ran; the command may still go on in the
    /// machine, as the channel closes without a PTY to hang up.
    Interrupted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunState {
    Waiting,
    /// Logging in, which may wait on the user for the host key; the command
    /// has not been sent.
    Connecting,
    Running,
    Ok,
    Failed(Failure),
    /// Not run: an earlier machine failed with "stop on the first failure",
    /// or the user stopped the batch before its turn.
    Skipped,
}

/// One line of the result.
#[derive(Debug, Clone)]
pub struct MachineRun {
    pub id: String,
    pub name: String,
    pub host: String,
    pub state: RunState,
    pub elapsed: Duration,
    /// Shared, as the window copies the lines every frame.
    pub output: Arc<str>,
    /// Bytes of output that did not fit before `output`.
    pub cut: usize,
    pub open: bool,
}

impl MachineRun {
    pub fn new(id: &str, name: &str, host: &str) -> Self {
        Self {
            id: id.to_string(),
            name: name.to_string(),
            host: host.to_string(),
            state: RunState::Waiting,
            elapsed: Duration::ZERO,
            output: Arc::from(""),
            cut: 0,
            open: false,
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new(&self.id, &self.name, &self.host);
    }

    pub fn busy(&self) -> bool {
        matches!(self.state, RunState::Waiting | RunState::Connecting | RunState::Running)
    }

    pub fn failed(&self) -> bool {
        matches!(self.state, RunState::Failed(_))
    }
}

/// What one machine gave: the result of the command, or why it failed.
pub type Outcome = Result<trinect_ssh::Exec, String>;

pub type Runs = Arc<Mutex<Vec<MachineRun>>>;

/// Runs `login` for the lines at `picked` of `runs` and then the command it
/// gives, and writes each result in its line as it comes; `changed` is
/// called after every change. Only the command counts against the timeout:
/// the login may wait on the user for the host key, and has its own. The
/// command writes its output into the `ExecOutput` given to `login`, which
/// a command cut by the timeout leaves in its line.
/// `stop` ends the batch: the lines whose command was sent become
/// interrupted, the ones waiting or still logging in not run.
pub async fn run_batch<L, F, G, C>(
    runs: Runs,
    picked: Vec<usize>,
    plan: Plan,
    stop: Arc<Notify>,
    login: L,
    changed: C,
) where
    L: Fn(usize, ExecOutput) -> F + Send + Sync + 'static,
    F: Future<Output = Result<G, String>> + Send + 'static,
    G: Future<Output = Outcome> + Send + 'static,
    C: Fn() + Send + Sync + 'static,
{
    let login = Arc::new(login);
    let changed = Arc::new(changed);
    let mut stopped = false;
    match plan.order {
        Order::Serial => {
            let mut failed = false;
            for index in picked {
                if failed || stopped {
                    set(&runs, index, |run| run.state = RunState::Skipped);
                    changed();
                    continue;
                }
                tokio::select! {
                    () = run_one(&runs, index, plan.timeout, login.as_ref(), changed.as_ref()) => {}
                    () = stop.notified() => stopped = true,
                }
                failed = plan.stop_on_fail && lock(&runs)[index].failed();
            }
        }
        Order::Parallel => {
            let gate = Arc::new(Semaphore::new(plan.limit.max(1)));
            let mut tasks = JoinSet::new();
            for index in picked {
                let (runs, gate, login, changed) =
                    (runs.clone(), gate.clone(), login.clone(), changed.clone());
                tasks.spawn(async move {
                    let _permit = gate.acquire().await.expect("the gate is never closed");
                    run_one(&runs, index, plan.timeout, login.as_ref(), changed.as_ref()).await;
                });
            }
            loop {
                tokio::select! {
                    next = tasks.join_next() => if next.is_none() { break },
                    () = stop.notified() => {
                        stopped = true;
                        // Waits for every task to end, so none writes its
                        // line after it is marked.
                        tasks.abort_all();
                        while tasks.join_next().await.is_some() {}
                        break;
                    }
                }
            }
        }
    }
    if stopped {
        for run in lock(&runs).iter_mut() {
            match run.state {
                RunState::Running => run.state = RunState::Failed(Failure::Interrupted),
                RunState::Waiting | RunState::Connecting => run.state = RunState::Skipped,
                _ => {}
            }
        }
        changed();
    }
}

async fn run_one<L, F, G>(
    runs: &Runs,
    index: usize,
    timeout: Duration,
    login: &L,
    changed: &(dyn Fn() + Send + Sync),
) where
    L: Fn(usize, ExecOutput) -> F,
    F: Future<Output = Result<G, String>>,
    G: Future<Output = Outcome>,
{
    set(runs, index, |run| run.state = RunState::Connecting);
    changed();
    let started = Instant::now();
    let partial = ExecOutput::default();
    let outcome = match login(index, partial.clone()).await {
        Ok(command) => {
            set(runs, index, |run| run.state = RunState::Running);
            changed();
            tokio::time::timeout(timeout, command).await.map_err(|_| ())
        }
        Err(reason) => Ok(Err(reason)),
    };
    let elapsed = started.elapsed();
    set(runs, index, |run| {
        run.elapsed = elapsed;
        match outcome {
            Ok(Ok(exec)) => {
                run.state = match exec.code {
                    Some(0) => RunState::Ok,
                    code => RunState::Failed(Failure::Exit(code)),
                };
                run.output = String::from_utf8_lossy(&exec.output).into();
                run.cut = exec.cut;
            }
            Ok(Err(reason)) => {
                run.state = RunState::Failed(Failure::Connect);
                run.output = reason.into();
            }
            Err(()) => {
                run.state = RunState::Failed(Failure::Timeout);
                let exec = partial.exec(None);
                run.output = String::from_utf8_lossy(&exec.output).into();
                run.cut = exec.cut;
            }
        }
    });
    changed();
}

/// Logs in to one machine and gives the command to run there, which closes
/// the connection when it ends.
pub async fn login(
    config: &trinect_ssh::Config,
    prompt: trinect_ssh::HostKeyPrompt,
    command: String,
    sudo_password: Option<String>,
    output: ExecOutput,
) -> Result<impl Future<Output = Outcome> + Send + use<>, String> {
    let link =
        trinect_ssh::Connection::open(config, prompt).await.map_err(|e| crate::failure::ssh_error(&e))?;
    Ok(async move {
        let result = link
            .exec_into(&command, sudo_password.as_deref(), &output)
            .await
            .map_err(|e| crate::failure::ssh_error(&e));
        link.close().await;
        result
    })
}

/// Logs in to one machine and gives the download of the files `remote`
/// names there into `folder`, which closes the connection when it ends.
pub async fn fetch(
    config: &trinect_ssh::Config,
    prompt: trinect_ssh::HostKeyPrompt,
    remote: String,
    folder: PathBuf,
) -> Result<impl Future<Output = Outcome> + Send + use<>, String> {
    let link =
        trinect_ssh::Connection::open(config, prompt).await.map_err(|e| crate::failure::ssh_error(&e))?;
    Ok(async move {
        let fetched = fetch_files(&link, &remote, &folder).await;
        link.close().await;
        // The login worked: a missing file or a full disk is a failure of
        // this machine, told in its output.
        let (code, lines) = match fetched {
            Ok(lines) => (0, lines),
            Err(reason) => (1, vec![reason]),
        };
        Ok(trinect_ssh::Exec { code: Some(code), output: lines.join("\n").into_bytes(), cut: 0 })
    })
}

/// The command that lists the regular files `remote` names, one a line.
/// The server's shell expands it, so `$(date +%F)` or a `*` reach the log
/// of the day.
fn list_command(remote: &str) -> String {
    format!("for f in {remote}; do [ -f \"$f\" ] && printf '%s\\n' \"$f\"; done; true") // shell
}

/// The local folder of one machine: `<group>/<name>` in `base`, each part
/// made safe for this disk.
pub fn machine_folder(base: &Path, group: &str, name: &str) -> PathBuf {
    let safe = |part: &str| crate::sftp::safe_local_name(part).unwrap_or_else(|| "_".into());
    let mut folder = base.to_path_buf();
    folder.extend(group.split(crate::catalog::FOLDER_SEPARATOR).filter(|part| !part.is_empty()).map(safe));
    folder.push(safe(name));
    folder
}

/// Copies each file and gives a line with its SHA-256, path and size.
async fn fetch_files(
    link: &trinect_ssh::Connection,
    remote: &str,
    folder: &Path,
) -> Result<Vec<String>, String> {
    let listed = link.exec(&list_command(remote), None).await.map_err(|e| crate::failure::ssh_error(&e))?;
    let paths: Vec<String> =
        String::from_utf8_lossy(&listed.output).lines().filter(|l| !l.is_empty()).map(String::from).collect();
    if paths.is_empty() {
        return Err(t!("multi-fetch-none", path = remote));
    }
    let sftp = link.sftp().await.map_err(|e| crate::failure::ssh_error(&e))?;
    tokio::fs::create_dir_all(folder).await.map_err(|e| e.to_string())?;
    let mut lines = Vec::new();
    for path in paths {
        let name =
            crate::sftp::safe_local_name(trinect_ssh::sftp::file_name(&path)).unwrap_or_else(|| "_".into());
        // An earlier download of the same day is kept, not replaced.
        let local = crate::sftp::unique_local(folder, &name, &[]);
        match copy_hashed(&sftp, &path, &local).await {
            Ok((size, sum)) => lines.push(format!("{sum}  {}  ({size} B)", local.display())),
            Err(error) => {
                let _ = tokio::fs::remove_file(&local).await;
                return Err(format!("{path}: {error}"));
            }
        }
    }
    Ok(lines)
}

async fn copy_hashed(sftp: &trinect_ssh::Sftp, remote: &str, local: &Path) -> Result<(u64, String), String> {
    let mut reader = sftp.open_read(remote, 0).await.map_err(|e| crate::failure::ssh_error(&e))?;
    let mut writer = tokio::fs::File::create(local).await.map_err(|e| e.to_string())?;
    let (mut hasher, mut size, mut buffer) = (Sha256::new(), 0u64, vec![0u8; 64 * 1024]);
    loop {
        let read = reader.read(&mut buffer).await.map_err(|e| e.to_string())?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        writer.write_all(&buffer[..read]).await.map_err(|e| e.to_string())?;
        size += read as u64;
    }
    writer.flush().await.map_err(|e| e.to_string())?;
    writer.sync_all().await.map_err(|e| e.to_string())?;
    Ok((size, hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect()))
}

fn lock(runs: &Runs) -> std::sync::MutexGuard<'_, Vec<MachineRun>> {
    runs.lock().expect("runs lock poisoned")
}

fn set(runs: &Runs, index: usize, change: impl FnOnce(&mut MachineRun)) {
    if let Some(run) = lock(runs).get_mut(index) {
        change(run);
    }
}

/// "0,8 s" in Portuguese, "0.8 s" in English.
pub fn seconds(elapsed: Duration, comma: bool) -> String {
    let text = format!("{:.1} s", elapsed.as_secs_f32());
    if comma { text.replace('.', ",") } else { text }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn each_machine_downloads_to_its_group_and_name() {
        let base = Path::new("baixados");
        let expected: PathBuf = ["baixados", "Filiais", "Filial 117", "Estação 301"].iter().collect();
        assert_eq!(machine_folder(base, "Filiais/Filial 117", "Estação 301"), expected);
        assert_eq!(machine_folder(base, "", "PDV 2"), base.join("PDV 2"));
        // A name never leaves the folder of its group.
        assert_eq!(machine_folder(base, "", "../etc"), base.join(".._etc"));
    }

    #[cfg(unix)]
    #[test]
    fn the_shell_of_the_server_expands_the_path_of_the_files() {
        let dir = std::env::temp_dir().join(format!("trinect-fetch-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        for name in ["a.log", "b.log", "c.txt"] {
            std::fs::write(dir.join(name), name).unwrap();
        }
        let list = |remote: String| {
            let output =
                std::process::Command::new("sh").arg("-c").arg(list_command(&remote)).output().unwrap();
            assert!(output.status.success());
            String::from_utf8(output.stdout).unwrap()
        };
        let dir_text = dir.display().to_string();
        assert_eq!(list(format!("{dir_text}/*.log")), format!("{dir_text}/a.log\n{dir_text}/b.log\n"));
        assert_eq!(list(format!("{dir_text}/$(printf c).txt")), format!("{dir_text}/c.txt\n"));
        // Folders and paths that match nothing are left out.
        assert_eq!(list(format!("{dir_text}/sub {dir_text}/*.gz")), "");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn words(command: &str) -> Vec<String> {
        danger_words(command)
    }

    #[test]
    fn finds_the_dangerous_words_once_and_in_order() {
        assert_eq!(words("sudo systemctl restart nginx"), ["sudo", "systemctl restart"]);
        assert_eq!(words("rm -rf /tmp/x; rm y"), ["rm"]);
        assert_eq!(words("cd /; reboot"), ["reboot"]);
        assert_eq!(words("(shutdown -h now)"), ["shutdown"]);
        assert_eq!(words("mkfs.ext4 /dev/sdb1 && dd if=/dev/zero of=x"), ["mkfs.ext4", "dd"]);
        assert_eq!(words("true|halt"), ["halt"]);
        assert_eq!(words("systemctl  stop nginx"), ["systemctl  stop"]);
        assert_eq!(words("poweroff"), ["poweroff"]);
        // Like the mockup, a word is flagged even as an argument.
        assert_eq!(words("echo rm"), ["rm"]);
    }

    #[test]
    fn leaves_harmless_commands_alone() {
        for command in [
            "df -h /",
            "free -m",
            "uptime",
            "systemctl status nginx",
            "systemctl restarted",
            "ls -l rmdir",
            "rm;",
            "grep sudoers /etc/group",
            "cat format.dd",
            "mkfs.",
        ] {
            assert!(words(command).is_empty(), "{command}");
        }
    }

    #[test]
    fn sudo_needs_a_following_space() {
        assert!(has_sudo("sudo apt update"));
        assert!(has_sudo("cd /; sudo -n true"));
        assert!(!has_sudo("sudo"));
        assert!(!has_sudo("visudo -c"));
    }

    #[test]
    fn a_path_backquote_or_backslash_does_not_hide_the_command() {
        assert_eq!(words("/usr/bin/rm -rf /srv"), ["rm"]);
        assert_eq!(words("/sbin/reboot"), ["reboot"]);
        assert_eq!(words("echo `rm x`"), ["rm"]);
        assert_eq!(words("`reboot`"), ["reboot"]);
        assert_eq!(words("\\rm x"), ["rm"]);
        assert_eq!(words("/sbin/mkfs.ext4 /dev/sdb1"), ["mkfs.ext4"]);
        assert_eq!(words("/usr/bin/sudo cmd"), ["sudo"]);
        assert!(words("ls /usr/bin/rmdir").is_empty());
        assert!(has_sudo("/usr/bin/sudo cmd"));
        assert!(has_sudo("echo `sudo id`"));
        assert!(has_sudo("\\sudo id"));
        assert!(!has_sudo("/usr/bin/visudo -c"));
    }

    fn machines(count: usize) -> Runs {
        let runs = (0..count).map(|n| MachineRun::new(&format!("id{n}"), &format!("m{n}"), "h")).collect();
        Arc::new(Mutex::new(runs))
    }

    fn plan(order: Order, stop_on_fail: bool) -> Plan {
        Plan { order, stop_on_fail, limit: MAX_PARALLEL, timeout: Duration::from_secs(5) }
    }

    fn exited(code: u32, output: &str) -> Outcome {
        Ok(trinect_ssh::Exec { code: Some(code), output: output.as_bytes().to_vec(), cut: 0 })
    }

    /// A login that takes no time and gives `command`.
    async fn logged<G: Future<Output = Outcome>>(command: G) -> Result<G, String> {
        Ok(command)
    }

    async fn batch<L, F, G>(runs: &Runs, picked: Vec<usize>, plan: Plan, login: L)
    where
        L: Fn(usize, ExecOutput) -> F + Send + Sync + 'static,
        F: Future<Output = Result<G, String>> + Send + 'static,
        G: Future<Output = Outcome> + Send + 'static,
    {
        run_batch(runs.clone(), picked, plan, Arc::default(), login, || {}).await;
    }

    #[tokio::test]
    async fn each_machine_keeps_its_own_result() {
        let runs = machines(4);
        let login = |index: usize, _| async move {
            if index == 1 {
                return Err("connect to host 192.0.2.2 port 22: Connection refused".to_string());
            }
            Ok(async move {
                match index {
                    2 => exited(3, "no such file"),
                    _ => exited(0, &format!("out {index}")),
                }
            })
        };
        batch(&runs, vec![0, 1, 2, 3], plan(Order::Parallel, false), login).await;
        let runs = lock(&runs);
        assert_eq!(runs[0].state, RunState::Ok);
        assert_eq!(&*runs[0].output, "out 0");
        assert_eq!(runs[1].state, RunState::Failed(Failure::Connect));
        assert!(runs[1].output.contains("refused"));
        assert_eq!(runs[2].state, RunState::Failed(Failure::Exit(Some(3))));
        assert_eq!(&*runs[3].output, "out 3");
    }

    #[tokio::test]
    async fn serial_stops_at_the_first_failure_when_asked() {
        let exec =
            |index: usize, _| logged(async move { if index == 1 { exited(1, "") } else { exited(0, "") } });
        let runs = machines(3);
        batch(&runs, vec![0, 1, 2], plan(Order::Serial, true), exec).await;
        let states: Vec<_> = lock(&runs).iter().map(|run| run.state.clone()).collect();
        assert_eq!(states, [RunState::Ok, RunState::Failed(Failure::Exit(Some(1))), RunState::Skipped]);

        let runs = machines(3);
        batch(&runs, vec![0, 1, 2], plan(Order::Serial, false), exec).await;
        assert_eq!(lock(&runs)[2].state, RunState::Ok);
    }

    #[tokio::test]
    async fn parallel_never_runs_more_than_the_limit() {
        let now = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let (in_exec, peak_in_exec) = (now.clone(), peak.clone());
        let exec = move |_, _| {
            let (now, peak) = (in_exec.clone(), peak_in_exec.clone());
            logged(async move {
                let running = now.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(running, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(30)).await;
                now.fetch_sub(1, Ordering::SeqCst);
                exited(0, "")
            })
        };
        let runs = machines(7);
        let limited = Plan { limit: 3, ..plan(Order::Parallel, false) };
        batch(&runs, (0..7).collect(), limited, exec).await;
        assert_eq!(peak.load(Ordering::SeqCst), 3);
        assert!(lock(&runs).iter().all(|run| run.state == RunState::Ok));
    }

    #[tokio::test]
    async fn a_machine_that_hangs_times_out_alone() {
        let exec = |index: usize, _| {
            logged(async move {
                if index == 0 {
                    tokio::time::sleep(Duration::from_secs(10)).await;
                }
                exited(0, "")
            })
        };
        let runs = machines(2);
        let short = Plan { timeout: Duration::from_millis(50), ..plan(Order::Parallel, false) };
        let started = Instant::now();
        batch(&runs, vec![0, 1], short, exec).await;
        assert!(started.elapsed() < Duration::from_secs(2));
        let runs = lock(&runs);
        assert_eq!(runs[0].state, RunState::Failed(Failure::Timeout));
        assert!(runs[0].elapsed >= Duration::from_millis(50));
        assert_eq!(runs[1].state, RunState::Ok);
    }

    #[tokio::test]
    async fn a_timed_out_machine_keeps_the_output_that_came() {
        let login = |_, output: ExecOutput| {
            logged(async move {
                output.push(b"parte 1\n");
                std::future::pending::<()>().await;
                exited(0, "")
            })
        };
        let runs = machines(1);
        let short = Plan { timeout: Duration::from_millis(50), ..plan(Order::Serial, false) };
        batch(&runs, vec![0], short, login).await;
        let runs = lock(&runs);
        assert_eq!(runs[0].state, RunState::Failed(Failure::Timeout));
        assert_eq!(&*runs[0].output, "parte 1\n");
    }

    #[tokio::test]
    async fn the_host_key_question_does_not_count_against_the_timeout() {
        // The user takes longer than the timeout to answer before the login.
        let login = |_, _| async {
            tokio::time::sleep(Duration::from_millis(150)).await;
            Ok(async { exited(0, "") })
        };
        let runs = machines(2);
        let short = Plan { timeout: Duration::from_millis(50), ..plan(Order::Parallel, false) };
        batch(&runs, vec![0, 1], short, login).await;
        assert!(lock(&runs).iter().all(|run| run.state == RunState::Ok));
    }

    #[tokio::test]
    async fn the_output_that_did_not_fit_is_counted() {
        let login =
            |_, _| logged(async { Ok(trinect_ssh::Exec { code: Some(0), output: b"fim".to_vec(), cut: 9 }) });
        let runs = machines(1);
        batch(&runs, vec![0], plan(Order::Serial, false), login).await;
        let runs = lock(&runs);
        assert_eq!((&*runs[0].output, runs[0].cut), ("fim", 9));
    }

    /// Stops a batch of three once the machines of `hang`, which never end,
    /// are running, and gives the state of each.
    async fn stopped(order: Order, hang: &'static [usize]) -> Vec<RunState> {
        let login = move |index: usize, _| {
            logged(async move {
                if hang.contains(&index) {
                    std::future::pending::<()>().await;
                }
                exited(0, "")
            })
        };
        let runs = machines(3);
        let stop = Arc::new(Notify::new());
        let limited = Plan { limit: 2, ..plan(order, false) };
        let task = tokio::spawn(run_batch(runs.clone(), vec![0, 1, 2], limited, stop.clone(), login, || {}));
        while hang.iter().any(|&index| lock(&runs)[index].state != RunState::Running) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        stop.notify_one();
        task.await.unwrap();
        lock(&runs).iter().map(|run| run.state.clone()).collect()
    }

    #[tokio::test]
    async fn stopping_marks_the_running_and_the_waiting() {
        let interrupted = RunState::Failed(Failure::Interrupted);
        assert_eq!(
            stopped(Order::Serial, &[1]).await,
            [RunState::Ok, interrupted.clone(), RunState::Skipped]
        );
        assert_eq!(
            stopped(Order::Parallel, &[0, 1]).await,
            [interrupted.clone(), interrupted, RunState::Skipped]
        );
    }

    #[tokio::test]
    async fn stopping_during_the_login_marks_it_not_run() {
        // Machine 0 waits on its login, as on a host key question; machine 1
        // got its command and never ends.
        let login = |index: usize, _| async move {
            if index == 0 {
                std::future::pending::<()>().await;
            }
            Ok(async {
                std::future::pending::<()>().await;
                exited(0, "")
            })
        };
        let runs = machines(2);
        let stop = Arc::new(Notify::new());
        let task = tokio::spawn(run_batch(
            runs.clone(),
            vec![0, 1],
            plan(Order::Parallel, false),
            stop.clone(),
            login,
            || {},
        ));
        while lock(&runs)[0].state != RunState::Connecting || lock(&runs)[1].state != RunState::Running {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        stop.notify_one();
        task.await.unwrap();
        let states: Vec<_> = lock(&runs).iter().map(|run| run.state.clone()).collect();
        assert_eq!(states, [RunState::Skipped, RunState::Failed(Failure::Interrupted)]);
    }

    #[test]
    fn seconds_follow_the_language() {
        assert_eq!(seconds(Duration::from_millis(840), true), "0,8 s");
        assert_eq!(seconds(Duration::from_millis(840), false), "0.8 s");
    }

    /// Three OpenSSH containers, the third stopped. Ignored by default; to
    /// run:
    ///
    /// ```sh
    /// docker build -t trinect-sshd crates/trinect-ssh/tests/docker
    /// for n in 4 5 6; do docker run -d --name sv-multi-$n -p 127.0.0.1:222$n:22 trinect-sshd; done
    /// docker stop sv-multi-6
    /// cargo test -p trinect multi_run -- --ignored
    /// ```
    #[tokio::test]
    #[ignore = "needs three trinect-sshd containers"]
    async fn three_machines_one_down() {
        let keys = std::env::temp_dir().join(format!("trinect-multi-{}", std::process::id()));
        std::fs::create_dir_all(&keys).unwrap();
        let scratch = keys.clone();
        let key = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../trinect-ssh/tests/fixtures/keys/id_ed25519");
        let exec = move |index: usize, output| {
            let config = trinect_ssh::Config {
                port: 2224 + index as u16,
                use_agent: false,
                key_file: Some(key.clone()),
                known_hosts: keys.join("known_hosts"),
                ..trinect_ssh::Config::new("127.0.0.1", "ops").unwrap()
            };
            async move {
                let accept: trinect_ssh::HostKeyPrompt = Arc::new(|_| Box::pin(async { true }));
                login(&config, accept, "uptime; df -h / | tail -n 1".to_string(), None, output).await
            }
        };
        let runs = machines(3);
        batch(&runs, vec![0, 1, 2], plan(Order::Parallel, false), exec).await;
        let runs = runs.lock().unwrap();
        for run in &runs[..2] {
            assert_eq!(run.state, RunState::Ok, "{}", run.output);
            assert!(run.output.contains("load average"), "{}", run.output);
        }
        assert_eq!(runs[2].state, RunState::Failed(Failure::Connect), "{}", runs[2].output);
        std::fs::remove_dir_all(scratch).unwrap();
    }
}
