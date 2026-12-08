//! Against real OpenSSH in Docker, with x11vnc reachable only inside the
//! container. Ignored by default; to run:
//!
//! ```sh
//! docker build -t trinect-sshd crates/trinect-ssh/tests/docker
//! docker run -d --name trinect-sshd -p 127.0.0.1:2222:22 trinect-sshd
//! cargo test -p trinect-ssh --test openssh -- --ignored
//! ```

mod common;

use common::*;
use trinect_ssh::{Config, Connection, PtySize, ShellReader};

fn sshd_config(dir: &TempDir) -> Config {
    let port = std::env::var("TRINECT_SSHD_PORT").map_or(2222, |port| port.parse().unwrap());
    Config { password: None, ..config(port, dir) }
}

#[tokio::test]
#[ignore = "needs the trinect-sshd container"]
async fn openssh_password_and_keys() {
    let dir = TempDir::new("openssh");
    let password = Config { password: Some(PASSWORD.into()), ..sshd_config(&dir) };
    Connection::open(&password, accept_all()).await.unwrap();
    for (name, passphrase) in [
        ("id_ed25519", None),
        ("id_ed25519_pass", Some(PASSPHRASE)),
        ("id_rsa", None),
        ("id_rsa_pem", None),
        ("id_ecdsa_pass", Some(PASSPHRASE)),
    ] {
        let config = Config {
            key_file: Some(fixture(name)),
            key_passphrase: passphrase.map(String::from),
            ..sshd_config(&dir)
        };
        if let Err(error) = Connection::open(&config, accept_all()).await {
            panic!("{name}: {error}");
        }
    }
}

#[tokio::test]
#[ignore = "needs the trinect-sshd container"]
async fn openssh_vnc_through_tunnel() {
    let dir = TempDir::new("openssh-vnc");
    let config = Config { key_file: Some(fixture("id_ed25519")), ..sshd_config(&dir) };
    let connection = Connection::open(&config, accept_all()).await.unwrap();
    let tunnel = connection.tunnel("127.0.0.1", 5900).await.unwrap();
    let session = trinect_rfb::connect(tunnel, trinect_rfb::Config::default(), |_| {}).await.unwrap();
    let framebuffer = session.framebuffer.lock().unwrap();
    assert_eq!((framebuffer.width(), framebuffer.height()), (800, 600));
}

/// Reads until `needle` shows up in the output.
async fn read_until(reader: &mut ShellReader, needle: &str) -> String {
    let mut seen = String::new();
    let wait = async {
        while !seen.contains(needle) {
            seen.push_str(&String::from_utf8_lossy(&reader.read().await.expect("shell closed")));
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(5), wait)
        .await
        .unwrap_or_else(|_| panic!("no {needle:?} in {seen:?}"));
    seen
}

#[tokio::test]
#[ignore = "needs the trinect-sshd container"]
async fn openssh_shell_resizes_and_shares_the_connection() {
    let dir = TempDir::new("openssh-shell");
    let config = Config { key_file: Some(fixture("id_ed25519")), ..sshd_config(&dir) };
    let connection = Connection::open(&config, accept_all()).await.unwrap();
    let size = PtySize { cols: 80, rows: 24, width: 640, height: 384 };
    let (mut reader, writer) = connection.shell("xterm-256color", size, &[]).await.unwrap();
    writer.write(b"echo T=$TERM; stty size\r").await.unwrap();
    read_until(&mut reader, "24 80").await;
    writer.resize(PtySize { cols: 132, rows: 43, ..size }).await.unwrap();
    writer.write(b"stty size\r").await.unwrap();
    read_until(&mut reader, "43 132").await;

    let (mut second, second_writer) = connection.shell("xterm-256color", size, &[]).await.unwrap();
    second_writer.write(b"exit 7\r").await.unwrap();
    while second.read().await.is_some() {}
    assert_eq!(second.exit_status(), Some(7));
    writer.write(b"echo still-here\r").await.unwrap();
    read_until(&mut reader, "still-here\r\n").await;
}

/// The SFTP column follows a shell without OSC 7 by the `LC_` variable
/// it is opened with, which OpenSSH passes on with `AcceptEnv LC_*` (the
/// default of Debian and Ubuntu), and by its folder in `/proc`.
#[tokio::test]
#[ignore = "needs the trinect-sshd container"]
async fn openssh_shell_is_found_in_proc_by_its_variable() {
    let dir = TempDir::new("openssh-tag");
    let config = Config { key_file: Some(fixture("id_ed25519")), ..sshd_config(&dir) };
    let connection = Connection::open(&config, accept_all()).await.unwrap();
    let size = PtySize { cols: 80, rows: 24, width: 640, height: 384 };
    let tag = format!("teste-{}", std::process::id());
    let (mut reader, writer) =
        connection.shell("xterm-256color", size, &[("LC_TRINECT_TAB", tag.as_str())]).await.unwrap();
    writer.write(b"cd /var/log && echo moved-$((6*7))\r").await.unwrap();
    read_until(&mut reader, "moved-42").await;

    let find = format!(
        r#"for p in /proc/[0-9]*; do tr '\0' '\n' 2>/dev/null < "$p/environ" | grep -qx 'LC_TRINECT_TAB={tag}' && readlink "$p/cwd"; done"#
    );
    let exec = connection.exec(&find, None).await.unwrap();
    assert_eq!(String::from_utf8_lossy(&exec.output).trim(), "/var/log");
}
