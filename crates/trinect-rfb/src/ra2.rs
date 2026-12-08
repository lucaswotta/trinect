//! RSA-AES security types (5, 6, 129, 130), the scheme RealVNC calls RA2,
//! as published in the community RFB specification (rfbproto).
//!
//! Both sides exchange RSA public keys and RSA-encrypted randoms,
//! derive one AES key per direction from the randoms and confirm the keys
//! with a hash of both public keys. Every message after that is an AES-EAX
//! frame: a big-endian u16 length, which is also the associated data, the
//! ciphertext and a 16-byte tag; the nonce is a per-direction message count
//! in 16 little-endian bytes. The plain types (5, 129) keep the whole
//! session in such frames; the "ne" types (6, 130) return to plain RFB after
//! the credentials.

use std::sync::OnceLock;

use aes::{Aes128, Aes256};
use eax::aead::{AeadInOut, KeyInit};
use eax::{Eax, Nonce};
use rand::RngExt;
use rsa::traits::PublicKeyParts;
use rsa::{BoxedUint, Pkcs1v15Encrypt, PrivateKey, PublicKey};
use sha1::{Digest, Sha1};
use sha2::Sha256;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::client::{BoxedTransport, Config, Error, ServerKey};

pub(crate) const RA2: u8 = 5;
pub(crate) const RA2NE: u8 = 6;
pub(crate) const RA2_256: u8 = 129;
pub(crate) const RA2NE_256: u8 = 130;

const CLIENT_KEY_BITS: usize = 2048;
/// Random of each side: 16 bytes, 32 in the SHA-256 types. rfbproto does not
/// give the 32; RealVNC Server sends it.
const fn random_len(wide: bool) -> usize {
    if wide { 32 } else { 16 }
}
const TAG_LEN: usize = 16;
/// Largest plaintext of one frame; the length field is a u16.
const MAX_FRAME: usize = u16::MAX as usize;
const SUBTYPE_USER_PASSWORD: u8 = 1;
const SUBTYPE_PASSWORD: u8 = 2;

pub(crate) fn name(kind: u8) -> &'static str {
    match kind {
        RA2 => "RA2",
        RA2NE => "RA2ne",
        RA2_256 => "RA2-256",
        _ => "RA2ne-256",
    }
}

/// Runs the RSA-AES handshake for `kind` and returns the stream the RFB
/// session continues on: an encrypting wrapper for types 5 and 129, the
/// plain stream for 6 and 130.
pub(crate) async fn negotiate(
    mut stream: BoxedTransport,
    kind: u8,
    config: &Config,
) -> Result<BoxedTransport, Error> {
    let wide = matches!(kind, RA2_256 | RA2NE_256);

    let (server_key, server_key_blob) = read_public_key(&mut stream).await?;
    if let Some(check) = &config.server_key_check {
        let length = (server_key_blob.len() - 4) / 2;
        let offered = ServerKey {
            modulus: server_key_blob[4..4 + length].to_vec(),
            exponent: server_key_blob[4 + length..].to_vec(),
        };
        if !(check.0)(&offered) {
            return Err(Error::UntrustedServerKey(offered));
        }
    }
    let client_key = client_key().await?;
    let client_key_blob = public_key_blob(client_key.as_ref());
    stream.write_all(&client_key_blob).await?;

    let mut client_random = vec![0u8; random_len(wide)];
    rand::rng().fill(client_random.as_mut_slice());
    let encrypted = server_key
        .encrypt(&mut rand::rng(), Pkcs1v15Encrypt, &client_random)
        .map_err(|error| Error::Protocol(format!("RSA encryption: {error}")))?;
    stream.write_u16(encrypted.len() as u16).await?;
    stream.write_all(&encrypted).await?;
    stream.flush().await?;

    let length = usize::from(stream.read_u16().await?);
    if length != client_key.size() {
        return Err(Error::Protocol(format!("encrypted server random of {length} bytes")));
    }
    let mut encrypted = vec![0u8; length];
    stream.read_exact(&mut encrypted).await?;
    let server_random = client_key
        .decrypt(Pkcs1v15Encrypt, &encrypted)
        .map_err(|_| Error::Protocol("server random does not decrypt".into()))?;
    if server_random.len() != random_len(wide) {
        return Err(Error::Protocol(format!("server random of {} bytes", server_random.len())));
    }

    let (mut outgoing, mut incoming) = if wide {
        (
            FrameCipher::new(&digest::<Sha256>(&[&server_random, &client_random])),
            FrameCipher::new(&digest::<Sha256>(&[&client_random, &server_random])),
        )
    } else {
        (
            FrameCipher::new(&digest::<Sha1>(&[&server_random, &client_random])[..16]),
            FrameCipher::new(&digest::<Sha1>(&[&client_random, &server_random])[..16]),
        )
    };
    let (client_hash, server_hash) = if wide {
        (
            digest::<Sha256>(&[&client_key_blob, &server_key_blob]),
            digest::<Sha256>(&[&server_key_blob, &client_key_blob]),
        )
    } else {
        (
            digest::<Sha1>(&[&client_key_blob, &server_key_blob]),
            digest::<Sha1>(&[&server_key_blob, &client_key_blob]),
        )
    };

    // The specification has the server send its hash first and noVNC sends
    // the client's first; writing before reading works with either server.
    outgoing.write_frame(&mut stream, &client_hash).await?;
    stream.flush().await?;
    if incoming.read_frame(&mut stream).await? != server_hash {
        return Err(Error::Protocol("the server's key confirmation does not match".into()));
    }

    let subtype = incoming.read_frame(&mut stream).await?;
    let username = match subtype.as_slice() {
        [SUBTYPE_USER_PASSWORD] => config.username.as_deref().ok_or(Error::UsernameRequired)?,
        [SUBTYPE_PASSWORD] => "",
        other => return Err(Error::Protocol(format!("RSA-AES subtype {other:?}"))),
    };
    let password = config.password.as_deref().ok_or(Error::PasswordRequired)?;
    outgoing.write_frame(&mut stream, &credentials(username, password)?).await?;
    stream.flush().await?;

    if matches!(kind, RA2NE | RA2NE_256) {
        return Ok(stream);
    }
    Ok(encrypted_transport(stream, outgoing, incoming))
}

/// The client's RSA key, generated once per process. Generating 2048 bits
/// takes from a few hundred milliseconds to seconds, which every reconnect
/// attempt would spend inside its time limit; the key only carries the
/// server's random, fresh in every handshake, so reusing it is safe.
static CLIENT_KEY: OnceLock<PrivateKey> = OnceLock::new();

async fn client_key() -> Result<&'static PrivateKey, Error> {
    if let Some(key) = CLIENT_KEY.get() {
        return Ok(key);
    }
    // Pure Rust key generation takes long enough to stall the runtime.
    let key = tokio::task::spawn_blocking(|| PrivateKey::new(&mut rand::rng(), CLIENT_KEY_BITS))
        .await
        .map_err(|error| Error::Protocol(format!("RSA key generation: {error}")))?
        .map_err(|error| Error::Protocol(format!("RSA key generation: {error}")))?;
    Ok(CLIENT_KEY.get_or_init(|| key))
}

async fn read_public_key<S: AsyncRead + Unpin>(stream: &mut S) -> Result<(PublicKey, Vec<u8>), Error> {
    let bits = stream.read_u32().await?;
    let range = PublicKey::MIN_SIZE..=PublicKey::MAX_SIZE;
    if !range.contains(&(bits as usize)) {
        return Err(Error::Protocol(format!("server RSA key of {bits} bits")));
    }
    let length = (bits as usize).div_ceil(8);
    let mut blob = Vec::with_capacity(4 + 2 * length);
    blob.extend_from_slice(&bits.to_be_bytes());
    blob.resize(4 + 2 * length, 0);
    stream.read_exact(&mut blob[4..]).await?;
    let modulus = BoxedUint::from_be_slice_vartime(&blob[4..4 + length]);
    let exponent = BoxedUint::from_be_slice_vartime(&blob[4 + length..]);
    let key = PublicKey::new(modulus, exponent)
        .map_err(|error| Error::Protocol(format!("server RSA key: {error}")))?;
    Ok((key, blob))
}

/// Key length in bits, then modulus and exponent, each left-padded to the
/// modulus length.
fn public_key_blob(key: &PublicKey) -> Vec<u8> {
    let length = key.size();
    let mut blob = Vec::with_capacity(4 + 2 * length);
    blob.extend_from_slice(&(key.n().bit_width()).to_be_bytes());
    for value in [key.n_bytes(), key.e_bytes()] {
        blob.resize(blob.len() + length - value.len(), 0);
        blob.extend_from_slice(&value);
    }
    blob
}

fn digest<D: Digest>(parts: &[&[u8]]) -> Vec<u8> {
    let mut hasher = D::new();
    for part in parts {
        hasher.update(part);
    }
    hasher.finalize().to_vec()
}

fn credentials(username: &str, password: &str) -> Result<Vec<u8>, Error> {
    let mut message = Vec::with_capacity(2 + username.len() + password.len());
    for value in [username, password] {
        let length = u8::try_from(value.len()).map_err(|_| Error::CredentialTooLong)?;
        message.push(length);
        message.extend_from_slice(value.as_bytes());
    }
    Ok(message)
}

enum Cipher {
    Aes128(Box<Eax<Aes128>>),
    Aes256(Box<Eax<Aes256>>),
}

/// AES-EAX for one direction; the nonce counts the frames sent that way.
pub(crate) struct FrameCipher {
    cipher: Cipher,
    counter: u128,
}

impl FrameCipher {
    fn new(key: &[u8]) -> Self {
        let cipher = match key.len() {
            16 => Cipher::Aes128(Box::new(Eax::new_from_slice(key).expect("16-byte key"))),
            _ => Cipher::Aes256(Box::new(Eax::new_from_slice(key).expect("32-byte key"))),
        };
        FrameCipher { cipher, counter: 0 }
    }

    fn next_nonce(&mut self) -> Nonce<eax::aead::consts::U16> {
        let nonce = Nonce::from(self.counter.to_le_bytes());
        self.counter = self.counter.wrapping_add(1);
        nonce
    }

    /// Frames `plaintext`, which must fit one frame.
    pub(crate) fn seal(&mut self, plaintext: &[u8]) -> Vec<u8> {
        let length = (plaintext.len() as u16).to_be_bytes();
        let nonce = self.next_nonce();
        let mut frame = Vec::with_capacity(2 + plaintext.len() + TAG_LEN);
        frame.extend_from_slice(&length);
        frame.extend_from_slice(plaintext);
        let body = &mut frame[2..];
        let tag = match &self.cipher {
            Cipher::Aes128(cipher) => cipher.encrypt_inout_detached(&nonce, &length, body.into()),
            Cipher::Aes256(cipher) => cipher.encrypt_inout_detached(&nonce, &length, body.into()),
        }
        .expect("EAX encrypts any length");
        frame.extend_from_slice(&tag);
        frame
    }

    /// Decrypts the body and tag of a frame whose length field was `length`.
    pub(crate) fn open(
        &mut self,
        length: u16,
        mut body: Vec<u8>,
        tag: &[u8; TAG_LEN],
    ) -> Result<Vec<u8>, Error> {
        let associated = length.to_be_bytes();
        let nonce = self.next_nonce();
        let tag = (*tag).into();
        match &self.cipher {
            Cipher::Aes128(cipher) => {
                cipher.decrypt_inout_detached(&nonce, &associated, body.as_mut_slice().into(), &tag)
            }
            Cipher::Aes256(cipher) => {
                cipher.decrypt_inout_detached(&nonce, &associated, body.as_mut_slice().into(), &tag)
            }
        }
        .map_err(|_| Error::Protocol("RSA-AES frame fails authentication".into()))?;
        Ok(body)
    }

    async fn write_frame<S: AsyncWrite + Unpin>(
        &mut self,
        stream: &mut S,
        plaintext: &[u8],
    ) -> Result<(), Error> {
        for chunk in plaintext.chunks(MAX_FRAME) {
            stream.write_all(&self.seal(chunk)).await?;
        }
        Ok(())
    }

    async fn read_frame<S: AsyncRead + Unpin>(&mut self, stream: &mut S) -> Result<Vec<u8>, Error> {
        let length = stream.read_u16().await?;
        let mut body = vec![0u8; usize::from(length)];
        stream.read_exact(&mut body).await?;
        let mut tag = [0u8; TAG_LEN];
        stream.read_exact(&mut tag).await?;
        self.open(length, body, &tag)
    }
}

/// Moves plain RFB bytes between the returned stream and `inner` through
/// two tasks that frame and unframe them. Dropping the returned stream ends
/// both tasks, which drops `inner`; a frame that fails authentication ends
/// them as well, so the session sees the connection close.
fn encrypted_transport(
    inner: BoxedTransport,
    mut outgoing: FrameCipher,
    mut incoming: FrameCipher,
) -> BoxedTransport {
    let (session_side, pump_side) = tokio::io::duplex(1 << 20);
    let (mut inner_read, mut inner_write) = tokio::io::split(inner);
    let (mut plain_read, mut plain_write) = tokio::io::split(pump_side);
    tokio::spawn(async move {
        let mut buffer = vec![0u8; 1 << 14];
        while let Ok(read @ 1..) = plain_read.read(&mut buffer).await {
            let frame = outgoing.seal(&buffer[..read]);
            if inner_write.write_all(&frame).await.is_err() || inner_write.flush().await.is_err() {
                break;
            }
        }
        let _ = inner_write.shutdown().await;
    });
    tokio::spawn(async move {
        while let Ok(plaintext) = incoming.read_frame(&mut inner_read).await {
            if plain_write.write_all(&plaintext).await.is_err() {
                break;
            }
        }
        let _ = plain_write.shutdown().await;
    });
    Box::new(session_side)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_round_trip_uses_a_nonce_per_frame() {
        let key = [7u8; 16];
        let (mut sender, mut receiver) = (FrameCipher::new(&key), FrameCipher::new(&key));
        let first = sender.seal(b"hello");
        let second = sender.seal(b"hello");
        assert_ne!(first, second);
        for frame in [first, second] {
            let length = u16::from_be_bytes([frame[0], frame[1]]);
            let body = frame[2..frame.len() - TAG_LEN].to_vec();
            let tag: [u8; TAG_LEN] = frame[frame.len() - TAG_LEN..].try_into().unwrap();
            assert_eq!(receiver.open(length, body, &tag).unwrap(), b"hello");
        }
    }

    #[test]
    fn tampered_frame_is_rejected() {
        let key = [9u8; 32];
        let (mut sender, mut receiver) = (FrameCipher::new(&key), FrameCipher::new(&key));
        let mut frame = sender.seal(b"secret");
        frame[3] ^= 1;
        let body = frame[2..frame.len() - TAG_LEN].to_vec();
        let tag: [u8; TAG_LEN] = frame[frame.len() - TAG_LEN..].try_into().unwrap();
        assert!(receiver.open(6, body, &tag).is_err());
    }

    #[test]
    fn credentials_are_length_prefixed() {
        assert_eq!(credentials("ana", "pw").unwrap(), b"\x03ana\x02pw");
        assert_eq!(credentials("", "pw").unwrap(), b"\x00\x02pw");
        assert!(credentials("", &"x".repeat(256)).is_err());
    }
}
