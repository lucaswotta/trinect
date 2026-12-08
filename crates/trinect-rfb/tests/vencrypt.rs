//! VeNCrypt against an in-memory server that terminates TLS with rustls and
//! the test certificates in `fixtures/tls` (CA plus a server certificate for
//! `localhost` and 127.0.0.1).

use std::sync::Arc;

use rustls::ServerConfig;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream, duplex};
use tokio_rustls::TlsAcceptor;
use trinect_rfb::{Config, Error, TlsConfig, connect};

const CA: &[u8] = include_bytes!("fixtures/tls/ca.pem");
const SERVER_CERT: &[u8] = include_bytes!("fixtures/tls/server.pem");
const SERVER_KEY: &[u8] = include_bytes!("fixtures/tls/server.key");

const TLS_NONE: u32 = 257;
const TLS_VNC: u32 = 258;
const TLS_PLAIN: u32 = 259;
const X509_VNC: u32 = 261;
const X509_PLAIN: u32 = 262;

fn acceptor() -> TlsAcceptor {
    let certs = CertificateDer::pem_slice_iter(SERVER_CERT).collect::<Result<Vec<_>, _>>().unwrap();
    let key = PrivateKeyDer::from_pem_slice(SERVER_KEY).unwrap();
    let config = ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .unwrap();
    TlsAcceptor::from(Arc::new(config))
}

async fn read_n<S: AsyncRead + Unpin>(stream: &mut S, n: usize) -> Vec<u8> {
    let mut buf = vec![0u8; n];
    stream.read_exact(&mut buf).await.unwrap();
    buf
}

async fn finish<S: AsyncRead + AsyncWrite + Unpin>(tls: &mut S) {
    tls.write_all(&0u32.to_be_bytes()).await.unwrap();
    tls.flush().await.unwrap();
    read_n(tls, 1).await;
    let mut init = vec![0, 1, 0, 1];
    init.extend_from_slice(&[32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 16, 8, 0, 0, 0, 0]);
    init.extend_from_slice(&3u32.to_be_bytes());
    init.extend_from_slice(b"tls");
    tls.write_all(&init).await.unwrap();
    tls.flush().await.unwrap();
    // Keep the connection open until the client, done with ServerInit,
    // drops the session and closes it.
    let _ = tls.read_to_end(&mut Vec::new()).await;
}

/// Serves VeNCrypt offering `subtypes` and returns the one the client chose
/// plus the bytes of its inner authentication.
async fn serve(mut server: DuplexStream, subtypes: Vec<u32>) -> (u32, Vec<u8>) {
    server.write_all(b"RFB 003.008\n").await.unwrap();
    read_n(&mut server, 12).await;
    server.write_all(&[1, 19]).await.unwrap();
    assert_eq!(read_n(&mut server, 1).await, [19]);
    server.write_all(&[0, 2]).await.unwrap();
    assert_eq!(read_n(&mut server, 2).await, [0, 2]);
    server.write_all(&[0, subtypes.len() as u8]).await.unwrap();
    for subtype in &subtypes {
        server.write_all(&subtype.to_be_bytes()).await.unwrap();
    }
    let chosen = u32::from_be_bytes(read_n(&mut server, 4).await.try_into().unwrap());
    server.write_all(&[1]).await.unwrap();

    let Ok(mut tls) = acceptor().accept(server).await else { return (chosen, Vec::new()) };
    let inner = match chosen {
        TLS_VNC | X509_VNC => {
            tls.write_all(&[7u8; 16]).await.unwrap();
            tls.flush().await.unwrap();
            read_n(&mut tls, 16).await
        }
        TLS_PLAIN | X509_PLAIN => {
            let lengths = read_n(&mut tls, 8).await;
            let user = u32::from_be_bytes(lengths[..4].try_into().unwrap()) as usize;
            let password = u32::from_be_bytes(lengths[4..].try_into().unwrap()) as usize;
            read_n(&mut tls, user + password).await
        }
        _ => Vec::new(),
    };
    finish(&mut tls).await;
    (chosen, inner)
}

/// Connects and returns the security type and whether the session counts
/// as encrypted, the subtype the server saw chosen and the inner
/// authentication bytes.
async fn run(subtypes: Vec<u32>, config: Config) -> (Result<(String, bool), Error>, u32, Vec<u8>) {
    let (client_io, server_io) = duplex(1 << 16);
    let server = tokio::spawn(serve(server_io, subtypes));
    let result =
        connect(client_io, config, |_| {}).await.map(|session| (session.security.clone(), session.encrypted));
    let (chosen, inner) = server.await.unwrap();
    (result, chosen, inner)
}

fn x509(server_name: &str) -> TlsConfig {
    TlsConfig { server_name: Some(server_name.into()), ca_pem: Some(CA.to_vec()) }
}

#[tokio::test]
async fn x509_vnc_verifies_certificate_and_runs_vnc_auth() {
    let config = Config { password: Some("teste123".into()), tls: x509("localhost"), ..Config::default() };
    let (result, chosen, inner) = run(vec![TLS_VNC, X509_VNC], config).await;
    assert_eq!(result.unwrap(), ("VeNCrypt X509Vnc".into(), true));
    assert_eq!(chosen, X509_VNC);
    assert_eq!(inner.len(), 16, "DES response sent inside TLS");
}

#[tokio::test]
async fn x509_rejects_certificate_for_another_name() {
    let config = Config { password: Some("teste123".into()), tls: x509("vnc.example"), ..Config::default() };
    let (result, _, _) = run(vec![X509_VNC], config).await;
    assert!(matches!(result, Err(Error::CertificateRejected(_))), "{result:?}");
}

/// Without a CA anyone in the path can answer TLSPlain with a certificate
/// of their own and read the password; it is not used, and TLS that checks
/// no certificate does not count as encrypted.
#[tokio::test]
async fn tls_plain_is_not_used_without_ca() {
    let config =
        Config { username: Some("root".into()), password: Some("segredo".into()), ..Config::default() };
    let (result, chosen, inner) = run(vec![TLS_PLAIN, TLS_NONE], config).await;
    assert_eq!(result.unwrap(), ("VeNCrypt TLSNone".into(), false));
    assert_eq!(chosen, TLS_NONE);
    assert!(inner.is_empty());
}

#[tokio::test]
async fn x509_plain_sends_user_and_password_inside_verified_tls() {
    let config = Config {
        username: Some("root".into()),
        password: Some("segredo".into()),
        tls: x509("localhost"),
        ..Config::default()
    };
    let (result, chosen, inner) = run(vec![TLS_PLAIN, X509_PLAIN], config).await;
    assert_eq!(result.unwrap(), ("VeNCrypt X509Plain".into(), true));
    assert_eq!(chosen, X509_PLAIN);
    assert_eq!(inner, b"rootsegredo");
}

#[tokio::test]
async fn tls_none_without_credentials() {
    let (result, chosen, _) = run(vec![TLS_VNC, TLS_NONE], Config::default()).await;
    assert_eq!(result.unwrap(), ("VeNCrypt TLSNone".into(), false));
    assert_eq!(chosen, TLS_NONE);
}

#[tokio::test]
async fn without_ca_vnc_auth_is_preferred_over_vencrypt() {
    // TigerVNC's default "TLSVnc,VncAuth": its TLS subtypes need anonymous
    // Diffie-Hellman, so plain VncAuth is the type that works.
    let (client_io, mut server) = duplex(4096);
    let server_task = tokio::spawn(async move {
        server.write_all(b"RFB 003.008\n").await.unwrap();
        read_n(&mut server, 12).await;
        server.write_all(&[2, 19, 2]).await.unwrap();
        read_n(&mut server, 1).await
    });
    let config = Config { password: Some("teste123".into()), ..Config::default() };
    let _ =
        tokio::time::timeout(std::time::Duration::from_millis(200), connect(client_io, config, |_| {})).await;
    assert_eq!(server_task.await.unwrap(), [2]);
}
