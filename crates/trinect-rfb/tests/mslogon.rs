//! UltraVNC MS-Logon II (security type 113) against an in-memory server
//! written from the protocol description: Diffie-Hellman over 64 bits,
//! then the user name and password in DES-CBC under the shared secret.

use des::Des;
use des::cipher::generic_array::GenericArray;
use des::cipher::{BlockDecrypt, KeyInit};
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream, duplex};
use trinect_rfb::{Config, Error, connect};

/// 2^64 - 59, the largest 64-bit prime.
const MODULUS: u64 = u64::MAX - 58;
const GENERATOR: u64 = 5;

fn pow_mod(base: u64, mut exponent: u64, modulus: u64) -> u64 {
    let modulus = u128::from(modulus);
    let (mut base, mut result) = (u128::from(base) % modulus, 1u128);
    while exponent > 0 {
        if exponent & 1 == 1 {
            result = result * base % modulus;
        }
        base = base * base % modulus;
        exponent >>= 1;
    }
    result as u64
}

/// DES-CBC with the secret as key, its bits reversed as in VNC
/// authentication, and as IV.
fn decrypt(secret: [u8; 8], data: &[u8]) -> Vec<u8> {
    let cipher = Des::new_from_slice(&secret.map(u8::reverse_bits)).unwrap();
    let mut previous = secret;
    let mut plain = Vec::new();
    for block in data.chunks(8) {
        let mut out = [0u8; 8];
        out.copy_from_slice(block);
        cipher.decrypt_block(GenericArray::from_mut_slice(&mut out));
        plain.extend(out.iter().zip(previous).map(|(byte, chained)| byte ^ chained));
        previous.copy_from_slice(block);
    }
    plain
}

fn until_nul(field: &[u8]) -> &[u8] {
    &field[..field.iter().position(|&byte| byte == 0).unwrap()]
}

async fn read_n(server: &mut DuplexStream, n: usize) -> Vec<u8> {
    let mut buf = vec![0u8; n];
    server.read_exact(&mut buf).await.unwrap();
    buf
}

/// Serves MS-Logon II and returns the user name and password it decrypted.
async fn serve(mut server: DuplexStream) -> (Vec<u8>, Vec<u8>) {
    server.write_all(b"RFB 003.008\n").await.unwrap();
    read_n(&mut server, 12).await;
    server.write_all(&[1, 113]).await.unwrap();
    assert_eq!(read_n(&mut server, 1).await, [113]);
    let private = 0x1234_5678_9abc_def1u64;
    for value in [GENERATOR, MODULUS, pow_mod(GENERATOR, private, MODULUS)] {
        server.write_all(&value.to_be_bytes()).await.unwrap();
    }
    let client_public = u64::from_be_bytes(read_n(&mut server, 8).await.try_into().unwrap());
    let secret = pow_mod(client_public, private, MODULUS).to_be_bytes();
    let username = decrypt(secret, &read_n(&mut server, 256).await);
    let password = decrypt(secret, &read_n(&mut server, 64).await);
    server.write_all(&0u32.to_be_bytes()).await.unwrap();
    read_n(&mut server, 1).await;
    let mut init = vec![0, 1, 0, 1];
    init.extend_from_slice(&[32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 16, 8, 0, 0, 0, 0]);
    init.extend_from_slice(&5u32.to_be_bytes());
    init.extend_from_slice(b"ultra");
    server.write_all(&init).await.unwrap();
    (until_nul(&username).to_vec(), until_nul(&password).to_vec())
}

#[tokio::test]
async fn ms_logon_ii_sends_the_windows_account_encrypted() {
    let (client_io, server_io) = duplex(1 << 16);
    let server = tokio::spawn(serve(server_io));
    let config = Config {
        username: Some("DOMINIO\\ana".into()),
        password: Some("segredo".into()),
        private_link: true,
        ..Config::default()
    };
    let session = connect(client_io, config, |_| {}).await.unwrap();
    assert_eq!((session.security.as_str(), session.encrypted), ("MS-Logon II", false));
    let (username, password) = server.await.unwrap();
    assert_eq!(username, b"DOMINIO\\ana");
    assert_eq!(password, b"segredo");
}

#[tokio::test]
async fn ms_logon_ii_without_a_user_name_fails_clearly() {
    let (client_io, mut server) = duplex(4096);
    tokio::spawn(async move {
        server.write_all(b"RFB 003.008\n").await.unwrap();
        read_n(&mut server, 12).await;
        server.write_all(&[1, 113]).await.unwrap();
        read_n(&mut server, 1).await;
        server.write_all(&[1u8; 24]).await.unwrap();
        let _ = server.read_to_end(&mut Vec::new()).await;
    });
    let config = Config { password: Some("segredo".into()), private_link: true, ..Config::default() };
    let result = connect(client_io, config, |_| {}).await;
    assert!(matches!(result, Err(Error::UsernameRequired)), "{:?}", result.err());
}

/// A modulus of 0 used to be a division by zero in the exchange.
#[tokio::test]
async fn ms_logon_ii_with_a_zero_modulus_is_a_protocol_error() {
    let (client_io, mut server) = duplex(4096);
    tokio::spawn(async move {
        server.write_all(b"RFB 003.008\n").await.unwrap();
        read_n(&mut server, 12).await;
        server.write_all(&[1, 113]).await.unwrap();
        read_n(&mut server, 1).await;
        server.write_all(&[0u8; 24]).await.unwrap();
        let _ = server.read_to_end(&mut Vec::new()).await;
    });
    let config = Config {
        username: Some("ana".into()),
        password: Some("x".into()),
        private_link: true,
        ..Config::default()
    };
    let result = connect(client_io, config, |_| {}).await;
    assert!(matches!(result, Err(Error::Protocol(_))), "{:?}", result.err());
}

/// Anyone in the path can answer with only type 113, pick the parameters
/// and read the account; outside a private link the client must not even
/// choose the type.
#[tokio::test]
async fn ms_logon_ii_outside_a_private_link_sends_nothing() {
    for minor in [b"RFB 003.003\n", b"RFB 003.008\n"] {
        let (client_io, mut server) = duplex(4096);
        let server = tokio::spawn(async move {
            server.write_all(minor).await.unwrap();
            read_n(&mut server, 12).await;
            match minor[10] {
                b'3' => server.write_all(&113u32.to_be_bytes()).await.unwrap(),
                _ => server.write_all(&[1, 113]).await.unwrap(),
            }
            let mut sent = Vec::new();
            let _ = server.read_to_end(&mut sent).await;
            sent
        });
        let config = Config {
            username: Some("ana".into()),
            password: Some("segredo".into()),
            ..Config::default()
        };
        let result = connect(client_io, config, |_| {}).await;
        assert!(matches!(result, Err(Error::MsLogonWithoutPrivateLink)), "{:?}", result.err());
        assert_eq!(server.await.unwrap(), b"", "the client wrote after the type list");
    }
}

/// A Windows password over 63 bytes used to be cut before encryption and
/// came back as a wrong password.
#[tokio::test]
async fn ms_logon_ii_refuses_a_password_it_cannot_carry() {
    let (client_io, mut server) = duplex(4096);
    let server = tokio::spawn(async move {
        server.write_all(b"RFB 003.008\n").await.unwrap();
        read_n(&mut server, 12).await;
        server.write_all(&[1, 113]).await.unwrap();
        read_n(&mut server, 1).await;
        for value in [GENERATOR, MODULUS, 7] {
            server.write_all(&value.to_be_bytes()).await.unwrap();
        }
        let mut sent = Vec::new();
        let _ = server.read_to_end(&mut sent).await;
        sent
    });
    let config = Config {
        username: Some("ana".into()),
        password: Some("x".repeat(64)),
        private_link: true,
        ..Config::default()
    };
    let result = connect(client_io, config, |_| {}).await;
    assert!(matches!(result, Err(Error::CredentialTooLong)), "{:?}", result.err());
    assert_eq!(server.await.unwrap(), b"");
}
