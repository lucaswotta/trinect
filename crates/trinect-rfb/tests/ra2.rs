//! RSA-AES (RA2) against an in-memory server written from the rfbproto
//! description: the server sends its random and its hash before reading the
//! client's, the order the specification gives.

use aes::{Aes128, Aes256};
use eax::Eax;
use eax::aead::{AeadInOut, KeyInit};
use rand::RngExt;
use rsa::traits::PublicKeyParts;
use rsa::{BoxedUint, Pkcs1v15Encrypt, PrivateKey, PublicKey};
use sha1::{Digest, Sha1};
use sha2::Sha256;
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream, duplex};
use trinect_rfb::{Config, Error, ServerKey, ServerKeyCheck, connect};

struct Direction {
    key: Vec<u8>,
    counter: u128,
    /// Plaintext opened but not yet consumed by `read_plain`.
    received: Vec<u8>,
}

impl Direction {
    fn seal(&mut self, plaintext: &[u8]) -> Vec<u8> {
        let length = (plaintext.len() as u16).to_be_bytes();
        let nonce = self.counter.to_le_bytes().into();
        self.counter += 1;
        let mut body = plaintext.to_vec();
        let tag = if self.key.len() == 16 {
            Eax::<Aes128>::new_from_slice(&self.key).unwrap().encrypt_inout_detached(
                &nonce,
                &length,
                body.as_mut_slice().into(),
            )
        } else {
            Eax::<Aes256>::new_from_slice(&self.key).unwrap().encrypt_inout_detached(
                &nonce,
                &length,
                body.as_mut_slice().into(),
            )
        }
        .unwrap();
        [&length[..], &body, &tag].concat()
    }

    async fn open(&mut self, server: &mut DuplexStream) -> Vec<u8> {
        let length = server.read_u16().await.unwrap();
        let mut body = vec![0u8; usize::from(length)];
        server.read_exact(&mut body).await.unwrap();
        let mut tag = [0u8; 16];
        server.read_exact(&mut tag).await.unwrap();
        let nonce = self.counter.to_le_bytes().into();
        self.counter += 1;
        let associated = length.to_be_bytes();
        if self.key.len() == 16 {
            Eax::<Aes128>::new_from_slice(&self.key).unwrap().decrypt_inout_detached(
                &nonce,
                &associated,
                body.as_mut_slice().into(),
                &tag.into(),
            )
        } else {
            Eax::<Aes256>::new_from_slice(&self.key).unwrap().decrypt_inout_detached(
                &nonce,
                &associated,
                body.as_mut_slice().into(),
                &tag.into(),
            )
        }
        .expect("client frame authenticates");
        body
    }

    /// Reads `n` bytes of the plain RFB stream after the handshake. The
    /// client frames whatever its session wrote since the last frame, so
    /// one frame may hold several messages, or part of one.
    async fn read_plain(&mut self, server: &mut DuplexStream, n: usize) -> Vec<u8> {
        while self.received.len() < n {
            let body = self.open(server).await;
            self.received.extend(body);
        }
        self.received.drain(..n).collect()
    }
}

fn hash(wide: bool, parts: &[&[u8]]) -> Vec<u8> {
    let joined = parts.concat();
    if wide { Sha256::digest(&joined).to_vec() } else { Sha1::digest(&joined).to_vec() }
}

fn key_blob(key: &PublicKey) -> Vec<u8> {
    let length = key.size();
    let mut blob = (key.n().bit_width()).to_be_bytes().to_vec();
    for value in [key.n_bytes(), key.e_bytes()] {
        blob.resize(blob.len() + length - value.len(), 0);
        blob.extend_from_slice(&value);
    }
    blob
}

async fn read_n(server: &mut DuplexStream, n: usize) -> Vec<u8> {
    let mut buf = vec![0u8; n];
    server.read_exact(&mut buf).await.unwrap();
    buf
}

/// Runs the server side through the credentials; returns them with both
/// directions' ciphers.
async fn server_handshake(
    server: &mut DuplexStream,
    offered: &[u8],
    kind: u8,
    subtype: u8,
) -> (Vec<u8>, Direction, Direction) {
    let (credentials, to_client, from_client, _) =
        server_handshake_keyed(server, offered, kind, subtype).await;
    (credentials, to_client, from_client)
}

/// `server_handshake`, also returning the key blob the client sent.
async fn server_handshake_keyed(
    server: &mut DuplexStream,
    offered: &[u8],
    kind: u8,
    subtype: u8,
) -> (Vec<u8>, Direction, Direction, Vec<u8>) {
    let wide = matches!(kind, 129 | 130);
    server.write_all(b"RFB 005.000\n").await.unwrap();
    assert_eq!(read_n(server, 12).await, b"RFB 003.008\n");
    server.write_u8(offered.len() as u8).await.unwrap();
    server.write_all(offered).await.unwrap();
    assert_eq!(read_n(server, 1).await, [kind]);

    let server_key = PrivateKey::new(&mut rand::rng(), 1024).unwrap();
    let server_blob = key_blob(server_key.as_ref());
    server.write_all(&server_blob).await.unwrap();

    let bits = server.read_u32().await.unwrap();
    let length = (bits as usize).div_ceil(8);
    let mut client_blob = bits.to_be_bytes().to_vec();
    client_blob.extend(read_n(server, 2 * length).await);
    let client_key = PublicKey::new(
        BoxedUint::from_be_slice_vartime(&client_blob[4..4 + length]),
        BoxedUint::from_be_slice_vartime(&client_blob[4 + length..]),
    )
    .unwrap();

    let mut server_random = vec![0u8; if wide { 32 } else { 16 }];
    rand::rng().fill(server_random.as_mut_slice());
    let encrypted = client_key.encrypt(&mut rand::rng(), Pkcs1v15Encrypt, &server_random).unwrap();
    server.write_u16(encrypted.len() as u16).await.unwrap();
    server.write_all(&encrypted).await.unwrap();

    let length = server.read_u16().await.unwrap();
    assert_eq!(usize::from(length), server_key.size());
    let encrypted = read_n(server, usize::from(length)).await;
    let client_random = server_key.decrypt(Pkcs1v15Encrypt, &encrypted).unwrap();
    assert_eq!(client_random.len(), server_random.len());

    let session_key = |first: &[u8], second: &[u8]| {
        let mut key = hash(wide, &[first, second]);
        key.truncate(if wide { 32 } else { 16 });
        key
    };
    let mut to_client =
        Direction { key: session_key(&client_random, &server_random), counter: 0, received: Vec::new() };
    let mut from_client =
        Direction { key: session_key(&server_random, &client_random), counter: 0, received: Vec::new() };

    server.write_all(&to_client.seal(&hash(wide, &[&server_blob, &client_blob]))).await.unwrap();
    assert_eq!(from_client.open(server).await, hash(wide, &[&client_blob, &server_blob]));
    server.write_all(&to_client.seal(&[subtype])).await.unwrap();
    let credentials = from_client.open(server).await;
    (credentials, to_client, from_client, client_blob)
}

fn server_init(name: &str) -> Vec<u8> {
    let mut init = vec![0, 4, 0, 3];
    init.extend_from_slice(&[32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 16, 8, 0, 0, 0, 0]);
    init.extend_from_slice(&(name.len() as u32).to_be_bytes());
    init.extend_from_slice(name.as_bytes());
    init
}

/// Credentials and a check that trusts every key, as after the user
/// accepted it.
fn credentials() -> Config {
    Config {
        username: Some("ana".into()),
        password: Some("segredo".into()),
        server_key_check: Some(ServerKeyCheck(Arc::new(|_| true))),
        ..Config::default()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn ra2_encrypts_the_whole_session() {
    let (client_io, mut server) = duplex(1 << 16);
    let server_task = tokio::spawn(async move {
        let (credentials, mut to_client, mut from_client) =
            server_handshake(&mut server, &[5, 2], 5, 1).await;
        assert_eq!(credentials, b"\x03ana\x07segredo");
        // SecurityResult and ServerInit in one frame: frames need not match
        // RFB messages.
        let mut plain = 0u32.to_be_bytes().to_vec();
        plain.extend(server_init("web"));
        server.write_all(&to_client.seal(&plain)).await.unwrap();
        assert_eq!(from_client.read_plain(&mut server, 1).await, [0], "shared flag, encrypted");
        assert_eq!(from_client.read_plain(&mut server, 1).await, [0], "SetPixelFormat, encrypted");
    });

    let session = connect(client_io, credentials(), |_| {}).await.unwrap();
    assert_eq!(session.name, "web");
    assert_eq!(session.security, "RA2");
    assert!(session.encrypted);
    server_task.await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn ra2_256_uses_full_sha256_keys_and_password_only() {
    let (client_io, mut server) = duplex(1 << 16);
    let server_task = tokio::spawn(async move {
        // Offer both so the test also checks the client prefers AES-256.
        let (credentials, mut to_client, mut from_client) =
            server_handshake(&mut server, &[5, 129], 129, 2).await;
        assert_eq!(credentials, b"\x00\x07segredo", "no user name for subtype 2");
        let mut plain = 0u32.to_be_bytes().to_vec();
        plain.extend(server_init("srv"));
        server.write_all(&to_client.seal(&plain)).await.unwrap();
        assert_eq!(from_client.read_plain(&mut server, 1).await, [0]);
    });

    let session = connect(client_io, credentials(), |_| {}).await.unwrap();
    assert_eq!(session.security, "RA2-256");
    assert!(session.encrypted);
    server_task.await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn ra2ne_returns_to_plain_rfb_after_the_credentials() {
    let (client_io, mut server) = duplex(1 << 16);
    let server_task = tokio::spawn(async move {
        server_handshake(&mut server, &[6], 6, 1).await;
        server.write_all(&0u32.to_be_bytes()).await.unwrap();
        server.write_all(&server_init("ne")).await.unwrap();
        assert_eq!(read_n(&mut server, 1).await, [0], "shared flag, plain");
    });

    let session = connect(client_io, credentials(), |_| {}).await.unwrap();
    assert_eq!(session.security, "RA2ne");
    assert!(!session.encrypted, "only the handshake is encrypted");
    server_task.await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn ra2_asking_for_a_user_name_without_one_fails_clearly() {
    let (client_io, mut server) = duplex(1 << 16);
    let server_task = tokio::spawn(async move {
        // The client gives up at the subtype, so the credentials never come.
        let mut sink = Vec::new();
        let _ = tokio::time::timeout(std::time::Duration::from_secs(30), async {
            server_handshake(&mut server, &[5], 5, 1).await;
        })
        .await;
        let _ = server.read_to_end(&mut sink).await;
    });
    let config = Config { password: Some("segredo".into()), ..Config::default() };
    let result = connect(client_io, config, |_| {}).await;
    assert!(matches!(result, Err(Error::UsernameRequired)), "{:?}", result.err());
    drop(server_task);
}

#[tokio::test(flavor = "multi_thread")]
async fn untrusted_server_key_stops_before_the_credentials() {
    let (client_io, mut server) = duplex(1 << 16);
    let server_task = tokio::spawn(async move {
        server.write_all(b"RFB 003.008\n").await.unwrap();
        assert_eq!(read_n(&mut server, 12).await, b"RFB 003.008\n");
        server.write_all(&[1, 5]).await.unwrap();
        assert_eq!(read_n(&mut server, 1).await, [5]);
        let server_key = PrivateKey::new(&mut rand::rng(), 1024).unwrap();
        server.write_all(&key_blob(server_key.as_ref())).await.unwrap();
        // Nothing follows: no client key, random or credentials.
        let mut rest = Vec::new();
        server.read_to_end(&mut rest).await.unwrap();
        assert!(rest.is_empty(), "client sent {} bytes", rest.len());
        server_key
    });
    let seen = Arc::new(Mutex::new(None));
    let config = Config {
        server_key_check: Some(ServerKeyCheck(Arc::new({
            let seen = Arc::clone(&seen);
            move |key: &ServerKey| {
                *seen.lock().unwrap() = Some(key.clone());
                false
            }
        }))),
        ..credentials()
    };
    let result = connect(client_io, config, |_| {}).await;
    let Err(Error::UntrustedServerKey(refused)) = result else {
        panic!("expected an untrusted key, got {:?}", result.err());
    };
    let server_key = server_task.await.unwrap();
    assert_eq!(seen.lock().unwrap().as_ref(), Some(&refused));
    let blob = key_blob(server_key.as_ref());
    assert_eq!(refused.modulus, blob[4..4 + 128]);
    assert_eq!(refused.exponent, blob[4 + 128..]);
}

#[tokio::test(flavor = "multi_thread")]
async fn ra2_without_a_key_check_is_not_counted_as_encrypted() {
    let (client_io, mut server) = duplex(1 << 16);
    let server_task = tokio::spawn(async move {
        let (_, mut to_client, mut from_client) = server_handshake(&mut server, &[5], 5, 1).await;
        let mut plain = 0u32.to_be_bytes().to_vec();
        plain.extend(server_init("web"));
        server.write_all(&to_client.seal(&plain)).await.unwrap();
        assert_eq!(from_client.read_plain(&mut server, 1).await, [0]);
    });
    let config = Config { server_key_check: None, ..credentials() };
    let session = connect(client_io, config, |_| {}).await.unwrap();
    assert_eq!(session.security, "RA2");
    assert!(!session.encrypted, "a key nobody checked does not prove the server");
    server_task.await.unwrap();
}

/// Each handshake used to generate a 2048-bit client key, which on a slow
/// machine took most of a reconnect attempt's time limit.
#[tokio::test(flavor = "multi_thread")]
async fn the_client_key_is_generated_once() {
    let mut blobs = Vec::new();
    for _ in 0..2 {
        let (client_io, mut server) = duplex(1 << 16);
        let server_task = tokio::spawn(async move {
            let (_, mut to_client, mut from_client, client_blob) =
                server_handshake_keyed(&mut server, &[5], 5, 1).await;
            let mut plain = 0u32.to_be_bytes().to_vec();
            plain.extend(server_init("web"));
            server.write_all(&to_client.seal(&plain)).await.unwrap();
            from_client.read_plain(&mut server, 1).await;
            client_blob
        });
        let session = connect(client_io, credentials(), |_| {}).await.unwrap();
        blobs.push(server_task.await.unwrap());
        drop(session);
    }
    assert_eq!(blobs[0], blobs[1]);
}

/// A server whose RSA-AES key is trusted and that answers with VncAuth
/// alone may be someone in the middle: the DES response would let them
/// break the password offline, so nothing is sent.
#[tokio::test]
async fn known_rsa_aes_server_offering_only_vnc_auth_gets_nothing() {
    for version in [&b"RFB 003.008\n"[..], b"RFB 003.003\n"] {
        let (client_io, mut server) = duplex(1 << 16);
        let server_task = tokio::spawn(async move {
            server.write_all(version).await.unwrap();
            read_n(&mut server, 12).await;
            match version {
                b"RFB 003.003\n" => server.write_all(&2u32.to_be_bytes()).await.unwrap(),
                _ => server.write_all(&[1, 2]).await.unwrap(),
            }
            server.write_all(&[7u8; 16]).await.unwrap();
            let mut rest = Vec::new();
            server.read_to_end(&mut rest).await.unwrap();
            rest
        });
        let config = Config { require_rsa_aes: true, ..credentials() };
        let result = connect(client_io, config, |_| {}).await;
        assert!(
            matches!(&result, Err(Error::RsaAesWithdrawn(offered)) if offered == &[2]),
            "{:?}",
            result.err()
        );
        assert!(server_task.await.unwrap().is_empty(), "no answer to the VncAuth challenge");
    }
}
