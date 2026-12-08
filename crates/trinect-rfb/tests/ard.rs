//! Apple Remote Desktop (security type 30) against an in-memory server
//! that greets as macOS Screen Sharing: Diffie-Hellman over the 1024-bit
//! Oakley group 2, then the account in AES-128-ECB under the MD5 of the
//! shared secret.

use aes::Aes128;
use aes::cipher::{BlockCipherDecrypt, KeyInit};
use num_bigint::BigUint;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream, duplex};
use trinect_rfb::{Config, Error, connect};

/// RFC 2409's second Oakley group, what macOS sends.
const PRIME: &str = "FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD129024E088A67CC74020BBEA63B139B22514A08798E3404DDEF9519B3CD3A431B302B0A6DF25F14374FE1356D6D51C245E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7EDEE386BFB5A899FA5AE9F24117C4B1FE649286651ECE65381FFFFFFFFFFFFFFFF";
const GENERATOR: u16 = 2;
const KEY_LENGTH: usize = 128;

fn padded(value: &BigUint) -> Vec<u8> {
    let bytes = value.to_bytes_be();
    let mut out = vec![0u8; KEY_LENGTH - bytes.len()];
    out.extend(bytes);
    out
}

fn until_nul(field: &[u8]) -> &[u8] {
    &field[..field.iter().position(|&byte| byte == 0).unwrap()]
}

async fn read_n(server: &mut DuplexStream, n: usize) -> Vec<u8> {
    let mut buf = vec![0u8; n];
    server.read_exact(&mut buf).await.unwrap();
    buf
}

/// Greets as macOS, offering types 30 and 2, and returns the type the
/// client picked.
async fn greet(server: &mut DuplexStream) -> u8 {
    server.write_all(b"RFB 003.889\n").await.unwrap();
    assert_eq!(read_n(server, 12).await, b"RFB 003.008\n");
    server.write_all(&[2, 30, 2]).await.unwrap();
    read_n(server, 1).await[0]
}

async fn server_init(server: &mut DuplexStream) {
    server.write_all(&0u32.to_be_bytes()).await.unwrap();
    read_n(server, 1).await;
    let mut init = vec![0, 1, 0, 1];
    init.extend_from_slice(&[32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 16, 8, 0, 0, 0, 0]);
    init.extend_from_slice(&3u32.to_be_bytes());
    init.extend_from_slice(b"mac");
    server.write_all(&init).await.unwrap();
}

/// Serves type 30 and returns the user name and password it decrypted.
async fn serve(mut server: DuplexStream) -> (Vec<u8>, Vec<u8>) {
    assert_eq!(greet(&mut server).await, 30);
    let prime = BigUint::parse_bytes(PRIME.as_bytes(), 16).unwrap();
    let private = BigUint::from(0x1234_5678_9abc_def1u64);
    let public = BigUint::from(GENERATOR).modpow(&private, &prime);
    server.write_all(&GENERATOR.to_be_bytes()).await.unwrap();
    server.write_all(&(KEY_LENGTH as u16).to_be_bytes()).await.unwrap();
    server.write_all(&padded(&prime)).await.unwrap();
    server.write_all(&padded(&public)).await.unwrap();
    let mut credentials = read_n(&mut server, 128).await;
    let client_public = BigUint::from_bytes_be(&read_n(&mut server, KEY_LENGTH).await);
    let secret = padded(&client_public.modpow(&private, &prime));
    let cipher = Aes128::new_from_slice(&md5::compute(secret).0).unwrap();
    for chunk in credentials.as_chunks_mut::<16>().0 {
        let mut block = aes::Block::from(*chunk);
        cipher.decrypt_block(&mut block);
        chunk.copy_from_slice(&block);
    }
    server_init(&mut server).await;
    (until_nul(&credentials[..64]).to_vec(), until_nul(&credentials[64..]).to_vec())
}

#[tokio::test]
async fn ard_sends_the_macos_account_encrypted() {
    let (client_io, server_io) = duplex(1 << 16);
    let server = tokio::spawn(serve(server_io));
    let config =
        Config { username: Some("ana".into()), password: Some("segredo".into()), ..Config::default() };
    let session = connect(client_io, config, |_| {}).await.unwrap();
    assert_eq!((session.security.as_str(), session.encrypted), ("Apple Remote Desktop", false));
    let (username, password) = server.await.unwrap();
    assert_eq!(username, b"ana");
    assert_eq!(password, b"segredo");
}

/// Without a user name macOS's VNC password is the way in.
#[tokio::test]
async fn ard_without_a_user_name_falls_back_to_the_vnc_password() {
    let (client_io, mut server) = duplex(4096);
    let server = tokio::spawn(async move {
        let chosen = greet(&mut server).await;
        if chosen == 2 {
            server.write_all(&[0u8; 16]).await.unwrap();
            read_n(&mut server, 16).await;
            server_init(&mut server).await;
        }
        chosen
    });
    let config = Config { password: Some("segredo".into()), ..Config::default() };
    let session = connect(client_io, config, |_| {}).await.unwrap();
    assert_eq!(session.security, "VNC");
    assert_eq!(server.await.unwrap(), 2);
}

/// A key of 64 KiB would keep the client exponentiating for minutes.
#[tokio::test]
async fn ard_refuses_an_oversized_key_before_reading_it() {
    for length in [0u16, 513, u16::MAX] {
        let (client_io, mut server) = duplex(4096);
        tokio::spawn(async move {
            greet(&mut server).await;
            server.write_all(&GENERATOR.to_be_bytes()).await.unwrap();
            server.write_all(&length.to_be_bytes()).await.unwrap();
            let _ = server.read_to_end(&mut Vec::new()).await;
        });
        let config =
            Config { username: Some("ana".into()), password: Some("segredo".into()), ..Config::default() };
        let result = connect(client_io, config, |_| {}).await;
        assert!(matches!(result, Err(Error::Protocol(_))), "{length}: {:?}", result.err());
    }
}

/// A password of 64 bytes or more does not fit its field; cutting it would
/// come back as a wrong password.
#[tokio::test]
async fn ard_refuses_a_password_it_cannot_carry() {
    let (client_io, mut server) = duplex(4096);
    let server = tokio::spawn(async move {
        greet(&mut server).await;
        server.write_all(&GENERATOR.to_be_bytes()).await.unwrap();
        server.write_all(&1u16.to_be_bytes()).await.unwrap();
        server.write_all(&[23, 5]).await.unwrap();
        let mut sent = Vec::new();
        let _ = server.read_to_end(&mut sent).await;
        sent
    });
    let config = Config { username: Some("ana".into()), password: Some("x".repeat(64)), ..Config::default() };
    let result = connect(client_io, config, |_| {}).await;
    assert!(matches!(result, Err(Error::CredentialTooLong)), "{:?}", result.err());
    assert_eq!(server.await.unwrap(), b"");
}
