//! Commands on a channel of their own against the in-process server, whose
//! fake `sudo` asks with the prompt the client gave it.

mod common;

use common::*;
use trinect_ssh::{Config, Connection, Exec, OUTPUT_LIMIT};

async fn run(command: &str, sudo_password: Option<&str>) -> Exec {
    let port = start_server("host_a", ALL_METHODS).await;
    let dir = TempDir::new("exec");
    let config = Config { password: Some(PASSWORD.into()), ..config(port, &dir) };
    let connection = Connection::open(&config, accept_all()).await.unwrap();
    let exec = connection.exec(command, sudo_password).await.unwrap();
    connection.close().await;
    exec
}

fn text(exec: &Exec) -> String {
    String::from_utf8_lossy(&exec.output).into_owned()
}

#[tokio::test]
async fn sudo_gets_the_password_once_without_echo() {
    // The command itself then prints what looks like another prompt.
    let exec = run("sudo [sudo] password for ops:", Some(PASSWORD)).await;
    let output = text(&exec);
    assert_eq!(exec.code, Some(0), "{output}");
    assert!(output.ends_with("[sudo] password for ops:"), "{output}");
    assert!(!output.contains(PASSWORD), "{output}");
    assert!(!output.contains("TRINECT-SUDO"), "{output}");
}

#[tokio::test]
async fn a_refused_password_is_not_sent_again() {
    let exec = run("sudo id", Some("errada")).await;
    let output = text(&exec);
    assert_eq!(exec.code, None, "{output}");
    assert!(output.contains("Sorry, try again."), "{output}");
    assert!(!output.contains("errada"), "{output}");
}

#[tokio::test]
async fn output_that_looks_like_a_prompt_gets_no_password() {
    // NOPASSWD: sudo never asks, and the command prints a prompt of its own.
    let exec = run("sudo nopasswd db_password:", Some(PASSWORD)).await;
    let output = text(&exec);
    assert_eq!(exec.code, Some(0), "{output}");
    assert!(output.ends_with("db_password:"), "{output}");
    assert!(!output.contains("stdin:"), "{output}");
    assert!(!output.contains(PASSWORD), "{output}");
}

#[tokio::test]
async fn a_large_output_keeps_only_its_end() {
    let size = OUTPUT_LIMIT + 100_000;
    let exec = run(&format!("yes {size}"), None).await;
    assert_eq!(exec.code, Some(0));
    assert_eq!(exec.output.len(), OUTPUT_LIMIT);
    assert_eq!(exec.cut, 100_000);
}

#[tokio::test]
async fn sudo_as_an_argument_is_left_alone() {
    let exec = run("sudo grep sudo /var/log/auth.log", Some(PASSWORD)).await;
    let output = text(&exec);
    assert_eq!(exec.code, Some(0), "{output}");
    assert!(output.ends_with("grep sudo /var/log/auth.log"), "{output}");
    assert!(!output.contains("-p"), "{output}");
}
