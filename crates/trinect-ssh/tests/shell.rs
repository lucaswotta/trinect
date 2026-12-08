mod common;

use common::*;
use trinect_ssh::{Config, Connection, PtySize};

const SIZE: PtySize = PtySize { cols: 80, rows: 24, width: 640, height: 384 };

async fn read_line(reader: &mut trinect_ssh::ShellReader) -> String {
    String::from_utf8(reader.read().await.expect("channel open")).unwrap()
}

#[tokio::test]
async fn shell_reports_pty_resizes_echoes_and_exits() {
    let port = start_server("host_a", ALL_METHODS).await;
    let dir = TempDir::new("shell");
    let config = Config { password: Some(PASSWORD.into()), ..config(port, &dir) };
    let connection = Connection::open(&config, accept_all()).await.unwrap();
    let (mut reader, writer) = connection.shell("xterm-256color", SIZE, &[]).await.unwrap();
    assert_eq!(read_line(&mut reader).await, "pty xterm-256color 80x24\r\n");

    writer.resize(PtySize { cols: 120, rows: 40, ..SIZE }).await.unwrap();
    assert_eq!(read_line(&mut reader).await, "size 120x40\r\n");
    writer.write("olá".as_bytes()).await.unwrap();
    assert_eq!(read_line(&mut reader).await, "olá");

    // A second shell shares the connection with the first.
    let (mut second, second_writer) = connection.shell("xterm-256color", SIZE, &[]).await.unwrap();
    assert_eq!(read_line(&mut second).await, "pty xterm-256color 80x24\r\n");
    second_writer.write(b"exit\r").await.unwrap();
    assert_eq!(second.read().await, None);
    assert_eq!(second.exit_status(), Some(3));

    writer.write(b"ainda aqui").await.unwrap();
    assert_eq!(read_line(&mut reader).await, "ainda aqui");
}
