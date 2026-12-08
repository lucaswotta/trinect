//! Authentication through a real `ssh-agent`. A separate test binary,
//! because it sets `SSH_AUTH_SOCK` for the whole process.

#![cfg(unix)]

mod common;

use std::process::{Child, Command, Stdio};
use std::time::Duration;

use common::*;
use trinect_ssh::{Attempt, Config, Connection, Error};

struct Agent(Child);

impl Drop for Agent {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[tokio::test]
async fn agent_keys_and_the_configured_credentials() {
    let dir = TempDir::new("agent");
    let socket = dir.0.join("agent.sock");
    let agent = Command::new("ssh-agent").arg("-D").arg("-a").arg(&socket).stdout(Stdio::null()).spawn();
    let _agent = Agent(agent.expect("ssh-agent"));
    for _ in 0..100 {
        if socket.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // SAFETY: this test binary has a single test and sets the variable
    // before any other thread reads the environment.
    unsafe { std::env::set_var("SSH_AUTH_SOCK", &socket) };

    let port = start_server("host_a", ALL_METHODS).await;
    let config = Config { use_agent: true, ..config(port, &dir) };

    // An empty agent is not an error by itself: the next method is tried.
    let error = Connection::open(&config, accept_all()).await.err().unwrap();
    let Error::AuthFailed { tried, .. } = &error else { panic!("{error}") };
    assert_eq!(tried, &[Attempt::AgentKeysRefused]);
    let with_password = Config { password: Some(PASSWORD.into()), ..config.clone() };
    Connection::open(&with_password, accept_all()).await.unwrap();

    // ssh-add refuses keys readable by others.
    for name in ["id_rsa", "id_ed25519"] {
        let key = dir.0.join(name);
        std::fs::copy(fixture(name), &key).unwrap();
        std::fs::set_permissions(&key, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
        let added =
            Command::new("ssh-add").arg("-q").arg(&key).env("SSH_AUTH_SOCK", &socket).status().unwrap();
        assert!(added.success(), "ssh-add {name}");
    }
    Connection::open(&config, accept_all()).await.unwrap();

    // More refused agent keys than the server allows must not use up the
    // attempts before the password or the key file set for the connection.
    let removed = Command::new("ssh-add").arg("-D").env("SSH_AUTH_SOCK", &socket).output().unwrap();
    assert!(removed.status.success(), "ssh-add -D");
    for number in 0..7 {
        let key = dir.0.join(format!("alheia{number}"));
        let made = Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-f"])
            .arg(&key)
            .status()
            .unwrap();
        assert!(made.success(), "ssh-keygen {number}");
        let added =
            Command::new("ssh-add").arg("-q").arg(&key).env("SSH_AUTH_SOCK", &socket).status().unwrap();
        assert!(added.success(), "ssh-add {number}");
    }
    let strict = start_server_with_limit("host_a", ALL_METHODS, 6).await;
    let strict_config = Config { port: strict, ..config.clone() };
    let with_password = Config { password: Some(PASSWORD.into()), ..strict_config.clone() };
    Connection::open(&with_password, accept_all()).await.unwrap();
    let with_key = Config { key_file: Some(fixture("id_ed25519")), ..strict_config.clone() };
    Connection::open(&with_key, accept_all()).await.unwrap();

    // With only the agent, the cause names the server's limit.
    let error = Connection::open(&strict_config, accept_all()).await.err().unwrap();
    let Error::AuthFailed { tried, .. } = &error else { panic!("{error}") };
    assert_eq!(tried.last(), Some(&Attempt::EndedByServer), "{tried:?}");
}
