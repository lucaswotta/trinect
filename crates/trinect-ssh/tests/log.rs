//! What russh logs while trinect-ssh logs in, at the most detailed level:
//! the app writes it to a file a user attaches to a report, so a password
//! or a key passphrase must never reach it. The logger is global, so this
//! file is its own test binary.

mod common;

use std::sync::Mutex;

use common::*;
use trinect_ssh::{Config, Connection};

static RECORDS: Mutex<String> = Mutex::new(String::new());

struct Capture;

impl log::Log for Capture {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }

    fn log(&self, record: &log::Record) {
        let line = format!("{} {} {}\n", record.level(), record.target(), record.args());
        RECORDS.lock().unwrap().push_str(&line);
    }

    fn flush(&self) {}
}

#[tokio::test]
async fn password_and_passphrase_stay_out_of_the_log() {
    log::set_logger(&Capture).unwrap();
    log::set_max_level(log::LevelFilter::Trace);
    let port = start_server("host_a", ALL_METHODS).await;
    let echo = start_echo().await;
    let dir = TempDir::new("log");
    let with_password = Config { password: Some(PASSWORD.into()), ..config(port, &dir) };
    let connection = Connection::open(&with_password, accept_all()).await.unwrap();
    assert_echo(&connection, echo).await;
    let with_key = Config {
        key_file: Some(fixture("id_ed25519_pass")),
        key_passphrase: Some(PASSPHRASE.into()),
        ..config(port, &dir)
    };
    Connection::open(&with_key, accept_all()).await.unwrap();
    let records = RECORDS.lock().unwrap();
    assert!(records.contains("russh"), "russh logged nothing: {records}");
    for secret in [PASSWORD, PASSPHRASE] {
        assert!(!records.contains(secret), "{secret:?} in the log:\n{records}");
    }
}
