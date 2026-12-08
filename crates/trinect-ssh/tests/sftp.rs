//! SFTP against real OpenSSH in Docker. Ignored by default; with the
//! container from `tests/openssh.rs` running:
//!
//! ```sh
//! TRINECT_SSHD_PORT=2222 TRINECT_SSHD_CONTAINER=trinect-sshd \
//!     cargo test --release -p trinect-ssh --test sftp -- --ignored --nocapture
//! ```
//!
//! The 1 GB tests pause the container in the middle of the transfer, which
//! drops the SSH connection on its keepalive, and check the sha256 after the
//! queue resumes. `TRINECT_SFTP_MB` makes the file smaller where disk or
//! time are short, as in the CI.

mod common;

use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
use trinect_ssh::transfer::{Direction, Job, JobState, Request};
use trinect_ssh::{Config, Connection, EntryKind, Link, Transfers};

const REMOTE_DIR: &str = "/home/ops/sftp-test";
// The tests run in parallel, each in a folder of its own.
const PART_DIR: &str = "/home/ops/sftp-test-part";
const WRITE_DIR: &str = "/home/ops/sftp-test-write";

fn sshd_config(dir: &TempDir) -> Config {
    let port = std::env::var("TRINECT_SSHD_PORT").map_or(2222, |port| port.parse().unwrap());
    Config { key_file: Some(fixture("id_ed25519")), ..config(port, dir) }
}

fn size_mb() -> u64 {
    std::env::var("TRINECT_SFTP_MB").map_or(1024, |size| size.parse().unwrap())
}

fn container() -> String {
    std::env::var("TRINECT_SSHD_CONTAINER").unwrap_or_else(|_| "trinect-sshd".into())
}

fn docker(args: &[&str]) -> String {
    let output = Command::new("docker").args(args).output().expect("docker runs");
    assert!(output.status.success(), "docker {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap()
}

fn remote_sh(script: &str) -> String {
    docker(&["exec", "-u", "ops", &container(), "sh", "-c", script])
}

fn sha256_local(path: &Path) -> String {
    let output = Command::new("sha256sum").arg(path).output().unwrap();
    String::from_utf8(output.stdout).unwrap().split_whitespace().next().unwrap().to_string()
}

fn sha256_remote(path: &str) -> String {
    remote_sh(&format!("sha256sum '{path}'")).split_whitespace().next().unwrap().to_string()
}

#[tokio::test]
#[ignore = "needs the trinect-sshd container"]
async fn openssh_sftp_lists_and_changes_files() {
    let dir = TempDir::new("sftp-ops");
    remote_sh(&format!(
        "rm -rf {REMOTE_DIR}; mkdir -p {REMOTE_DIR}/sub && printf abc > {REMOTE_DIR}/.oculto"
    ));
    let connection = Connection::open(&sshd_config(&dir), accept_all()).await.unwrap();
    let sftp = connection.sftp().await.unwrap();
    assert_eq!(sftp.canonicalize(".").await.unwrap(), "/home/ops");

    sftp.write_file(&format!("{REMOTE_DIR}/nota.txt"), b"ola").await.unwrap();
    sftp.mkdir(&format!("{REMOTE_DIR}/Nova")).await.unwrap();
    let entries = sftp.list(REMOTE_DIR).await.unwrap();
    let names: Vec<_> = entries.iter().map(|entry| entry.name.as_str()).collect();
    // Folders first, then by name.
    assert_eq!(names, ["Nova", "sub", ".oculto", "nota.txt"]);
    let note = &entries[3];
    assert_eq!((note.kind, note.size), (EntryKind::File, 3));
    assert!(note.modified.is_some());

    sftp.chmod(&note.path, 0o640).await.unwrap();
    assert_eq!(remote_sh(&format!("stat -c %a {REMOTE_DIR}/nota.txt")).trim(), "640");
    let ids = remote_sh("id -u; id -g");
    let mut ids = ids.split_whitespace().map(|id| id.parse::<u32>().unwrap());
    let (uid, gid) = (ids.next().unwrap(), ids.next().unwrap());
    // A user may chown to itself; anything else needs root.
    sftp.chown(&note.path, uid, gid).await.unwrap();
    assert!(sftp.chown(&note.path, 0, 0).await.is_err());

    sftp.rename(&note.path, &format!("{REMOTE_DIR}/sub/nota.txt")).await.unwrap();
    assert_eq!(sftp.read_file(&format!("{REMOTE_DIR}/sub/nota.txt")).await.unwrap(), b"ola");
    sftp.mkdir_all(&format!("{REMOTE_DIR}/a/b/c")).await.unwrap();
    sftp.remove(&format!("{REMOTE_DIR}/sub")).await.unwrap();
    sftp.remove(&format!("{REMOTE_DIR}/a")).await.unwrap();
    let left: Vec<_> = sftp.list(REMOTE_DIR).await.unwrap().into_iter().map(|entry| entry.name).collect();
    assert_eq!(left, ["Nova", ".oculto"]);
    assert!(sftp.stat(&format!("{REMOTE_DIR}/nada")).await.unwrap().is_none());

    // The shell and SFTP share the connection.
    let size = trinect_ssh::PtySize { cols: 80, rows: 24, width: 640, height: 384 };
    connection.shell("xterm-256color", size, &[]).await.unwrap();
    sftp.list("/").await.unwrap();
}

/// Waits until the job ends, pausing the container once it passes a third
/// of the file. Returns the job as it ended and whether it was seen
/// retrying.
async fn run_with_drop(transfers: &Transfers, id: u64) -> (Job, bool) {
    let third = size_mb() * 1024 * 1024 / 3;
    let mut paused_at: Option<Instant> = None;
    let mut unpaused = false;
    let mut retried = false;
    let started = Instant::now();
    loop {
        let job = transfers.jobs().into_iter().find(|job| job.id == id).unwrap();
        if job.state.is_finished() {
            return (job, retried);
        }
        if let JobState::Retrying { attempt, error } = &job.state
            && !retried
        {
            println!("tentativa {attempt} depois de: {error}");
            retried = true;
        }
        match paused_at {
            None if job.done > third => {
                println!("pausando o container em {} MB", job.done >> 20);
                docker(&["pause", &container()]);
                paused_at = Some(Instant::now());
            }
            // Longer than the six unanswered keepalives 5 s apart that a
            // connection survives, so the link does drop.
            Some(at) if !unpaused && at.elapsed() > Duration::from_secs(40) => {
                docker(&["unpause", &container()]);
                unpaused = true;
            }
            _ => {}
        }
        assert!(started.elapsed() < Duration::from_secs(600), "sem conclusão: {job:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the trinect-sshd container and 2 GB of disk"]
async fn openssh_transfers_1gb_resume_after_the_link_drops() {
    let dir = TempDir::new("sftp-1gb");
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sftp-1gb");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    remote_sh(&format!(
        "rm -rf {REMOTE_DIR}; mkdir -p {REMOTE_DIR} && dd if=/dev/urandom of={REMOTE_DIR}/grande.bin bs=1048576 count={}",
        size_mb()
    ));
    let remote_sum = sha256_remote(&format!("{REMOTE_DIR}/grande.bin"));

    let link = Arc::new(Link::new(sshd_config(&dir), accept_all()));
    let transfers = Transfers::start(Arc::clone(&link), &tokio::runtime::Handle::current(), || {});

    let local = work.join("grande.bin");
    let id = transfers.push(Request {
        direction: Direction::Download,
        local: local.clone(),
        remote: format!("{REMOTE_DIR}/grande.bin"),
    });
    let started = Instant::now();
    let (job, retried) = run_with_drop(&transfers, id).await;
    println!("download: {:?} em {:?}, retomado de {:?}", job.state, started.elapsed(), job.resumed_from);
    assert_eq!(job.state, JobState::Done);
    assert!(retried, "a queda não interrompeu o download");
    assert!(job.resumed_from.is_some_and(|offset| offset > size_mb() * 1024 * 1024 / 3));
    assert_eq!(sha256_local(&local), remote_sum);
    assert!(!work.join("grande.bin.part").exists());

    let id = transfers.push(Request {
        direction: Direction::Upload,
        local: local.clone(),
        remote: format!("{REMOTE_DIR}/enviado/grande.bin"),
    });
    let started = Instant::now();
    let (job, retried) = run_with_drop(&transfers, id).await;
    println!("upload: {:?} em {:?}, retomado de {:?}", job.state, started.elapsed(), job.resumed_from);
    assert_eq!(job.state, JobState::Done);
    assert!(retried, "a queda não interrompeu o upload");
    assert!(job.resumed_from.is_some_and(|offset| offset > 0));
    assert_eq!(sha256_remote(&format!("{REMOTE_DIR}/enviado/grande.bin")), remote_sum);
    assert_eq!(remote_sh(&format!("ls {REMOTE_DIR}/enviado")).trim(), "grande.bin");

    remote_sh(&format!("rm -rf {REMOTE_DIR}"));
    std::fs::remove_dir_all(&work).unwrap();
}

async fn wait_done(transfers: &Transfers, id: u64) -> Job {
    let started = Instant::now();
    loop {
        let job = transfers.jobs().into_iter().find(|job| job.id == id).unwrap();
        if job.state.is_finished() {
            return job;
        }
        assert!(started.elapsed() < Duration::from_secs(30), "sem conclusão: {job:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the trinect-sshd container"]
async fn openssh_a_new_job_ignores_a_part_it_did_not_write() {
    let dir = TempDir::new("sftp-part");
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sftp-part");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    remote_sh(&format!(
        "rm -rf {PART_DIR}; mkdir -p {PART_DIR} && printf novo-conteudo > {PART_DIR}/app.log \
         && printf ANTIGO > {PART_DIR}/enviado.log.part"
    ));
    // Left by an earlier download of an older version of the file.
    std::fs::write(work.join("app.log.part"), "ANTIGO").unwrap();

    let link = Arc::new(Link::new(sshd_config(&dir), accept_all()));
    let transfers = Transfers::start(Arc::clone(&link), &tokio::runtime::Handle::current(), || {});
    let id = transfers.push(Request {
        direction: Direction::Download,
        local: work.join("app.log"),
        remote: format!("{PART_DIR}/app.log"),
    });
    let job = wait_done(&transfers, id).await;
    assert_eq!((job.state, job.resumed_from), (JobState::Done, None));
    assert_eq!(std::fs::read(work.join("app.log")).unwrap(), b"novo-conteudo");

    let id = transfers.push(Request {
        direction: Direction::Upload,
        local: work.join("app.log"),
        remote: format!("{PART_DIR}/enviado.log"),
    });
    let job = wait_done(&transfers, id).await;
    assert_eq!((job.state, job.resumed_from), (JobState::Done, None));
    assert_eq!(remote_sh(&format!("cat {PART_DIR}/enviado.log")), "novo-conteudo");

    remote_sh(&format!("rm -rf {PART_DIR}"));
    std::fs::remove_dir_all(&work).unwrap();
}

#[tokio::test]
#[ignore = "needs the trinect-sshd container"]
async fn openssh_write_file_replaces_the_file_at_once() {
    let dir = TempDir::new("sftp-write");
    remote_sh(&format!(
        "rm -rf {WRITE_DIR}; mkdir -p {WRITE_DIR} && printf antigo > {WRITE_DIR}/app.conf \
         && chmod 640 {WRITE_DIR}/app.conf && ln -s app.conf {WRITE_DIR}/link.conf"
    ));
    let root_folder = "rm -rf /srv/fixo && mkdir -p /srv/fixo && printf antigo > /srv/fixo/app.conf \
                       && chown ops /srv/fixo/app.conf";
    docker(&["exec", &container(), "sh", "-c", root_folder]);
    let connection = Connection::open(&sshd_config(&dir), accept_all()).await.unwrap();
    let sftp = connection.sftp().await.unwrap();

    assert!(sftp.write_file(&format!("{WRITE_DIR}/app.conf"), b"novo").await.unwrap());
    let written = remote_sh(&format!("cat {WRITE_DIR}/app.conf; stat -c %a {WRITE_DIR}/app.conf"));
    assert_eq!(written, "novo640\n");
    // Through a link, the file it points at changes and the link stays.
    assert!(sftp.write_file(&format!("{WRITE_DIR}/link.conf"), b"pelo link").await.unwrap());
    let linked = remote_sh(&format!("readlink {WRITE_DIR}/link.conf; cat {WRITE_DIR}/app.conf"));
    assert_eq!(linked, "app.conf\npelo link");
    assert_eq!(remote_sh(&format!("ls {WRITE_DIR}")), "app.conf\nlink.conf\n");

    // A folder of root has no room for the temporary file: written in place.
    assert!(!sftp.write_file("/srv/fixo/app.conf", b"no lugar").await.unwrap());
    assert_eq!(remote_sh("cat /srv/fixo/app.conf; ls /srv/fixo"), "no lugarapp.conf\n");

    docker(&["exec", &container(), "rm", "-rf", "/srv/fixo"]);
    remote_sh(&format!("rm -rf {WRITE_DIR}"));
}
