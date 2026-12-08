use aes::Aes128;
use aes::cipher::{BlockCipherEncrypt, KeyInit as _};
use des::Des;
use des::cipher::generic_array::GenericArray;
use des::cipher::{BlockEncrypt, KeyInit};
use num_bigint::BigUint;

/// Response to the 16-byte VNC authentication challenge.
///
/// RFB uses the password (truncated or zero-padded to 8 bytes) as a DES key
/// with each byte's bit order reversed, a quirk inherited from the original
/// AT&T implementation.
pub fn vnc_auth_response(password: &str, challenge: &[u8; 16]) -> [u8; 16] {
    let mut key = [0u8; 8];
    for (slot, byte) in key.iter_mut().zip(password.bytes()) {
        *slot = byte.reverse_bits();
    }
    let cipher = Des::new_from_slice(&key).expect("DES key is always 8 bytes");
    let mut response = *challenge;
    for block in response.as_chunks_mut::<8>().0 {
        cipher.encrypt_block(GenericArray::from_mut_slice(block));
    }
    response
}

/// The client's answer in UltraVNC's MS-Logon II (security type 113),
/// which carries a Windows account: an 8-byte Diffie-Hellman exchange
/// whose shared secret is the DES key, and IV, that encrypts the user name
/// (256 bytes) and the password (64 bytes) in CBC mode. Both fields end in
/// a NUL and the rest is random. A 64-bit discrete logarithm is solved in
/// seconds and the server picks the parameters, so anyone who sees or
/// answers the exchange reads the account: it is only safe over a private
/// link. A value that does not fit with its NUL is refused rather than cut,
/// which the server would report as a wrong password.
///
/// `generator`, `modulus` and `server_public` are the server's three
/// big-endian values; `private` is the client's secret exponent.
pub fn ms_logon_ii_response(
    generator: u64,
    modulus: u64,
    server_public: u64,
    private: u64,
    username: &str,
    password: &str,
    fill: &mut dyn FnMut(&mut [u8]),
) -> Result<Vec<u8>, crate::Error> {
    if username.len() >= 256 || password.len() >= 64 {
        return Err(crate::Error::CredentialTooLong);
    }
    let public = pow_mod(generator, private, modulus);
    let secret = pow_mod(server_public, private, modulus).to_be_bytes();
    let mut response = public.to_be_bytes().to_vec();
    for (value, size) in [(username, 256), (password, 64)] {
        let mut field = vec![0u8; size];
        fill(&mut field);
        field[..value.len()].copy_from_slice(value.as_bytes());
        field[value.len()] = 0;
        des_cbc_encrypt(&secret, &mut field);
        response.extend_from_slice(&field);
    }
    Ok(response)
}

/// The client's answer in Apple Remote Desktop authentication (security
/// type 30), how macOS Screen Sharing takes a user account: a
/// Diffie-Hellman exchange over the server's generator and prime, whose
/// shared secret hashed with MD5 is the AES-128 key that encrypts, in ECB
/// mode, the user name and the password in 64-byte fields. Each field ends
/// in a NUL and the rest is random. Someone who only watches the link does
/// not read the account, but nothing identifies the server, so one who
/// answers in its place does. A value that does not fit with its NUL is
/// refused rather than cut, which the server would report as a wrong
/// password.
///
/// `prime` and `server_public` are the server's big-endian values, both as
/// long as the key; `private` is the client's secret exponent. The answer
/// is the 128 encrypted bytes and then the client's public key, as long as
/// the server's.
pub fn ard_response(
    generator: u16,
    prime: &[u8],
    server_public: &[u8],
    private: &[u8],
    username: &str,
    password: &str,
    fill: &mut dyn FnMut(&mut [u8]),
) -> Result<Vec<u8>, crate::Error> {
    if username.len() >= 64 || password.len() >= 64 {
        return Err(crate::Error::CredentialTooLong);
    }
    let modulus = BigUint::from_bytes_be(prime);
    if modulus <= BigUint::from(1u8) {
        return Err(crate::Error::Protocol("Apple Remote Desktop prime below 2".into()));
    }
    let private = BigUint::from_bytes_be(private);
    let public = BigUint::from(generator).modpow(&private, &modulus);
    let secret = BigUint::from_bytes_be(server_public).modpow(&private, &modulus);
    let cipher = Aes128::new_from_slice(&md5::compute(left_pad(&secret, prime.len())).0)
        .expect("MD5 gives the 16 bytes of an AES-128 key");
    let mut credentials = [0u8; 128];
    fill(&mut credentials);
    for (value, field) in [username, password].into_iter().zip(credentials.as_chunks_mut::<64>().0) {
        field[..value.len()].copy_from_slice(value.as_bytes());
        field[value.len()] = 0;
    }
    for chunk in credentials.as_chunks_mut::<16>().0 {
        let mut block = aes::Block::from(*chunk);
        cipher.encrypt_block(&mut block);
        chunk.copy_from_slice(&block);
    }
    let mut response = credentials.to_vec();
    response.extend(left_pad(&public, prime.len()));
    Ok(response)
}

/// `value` in big-endian bytes, zero-padded on the left to `length`; the
/// value is below a modulus of that length, so it always fits.
fn left_pad(value: &BigUint, length: usize) -> Vec<u8> {
    let bytes = value.to_bytes_be();
    let mut padded = vec![0u8; length.saturating_sub(bytes.len())];
    padded.extend(bytes);
    padded
}

/// `base` to the `exponent` modulo `modulus`, which must not be zero.
pub fn pow_mod(base: u64, mut exponent: u64, modulus: u64) -> u64 {
    let modulus = u128::from(modulus);
    let mut base = u128::from(base) % modulus;
    let mut result = 1 % modulus;
    while exponent > 0 {
        if exponent & 1 == 1 {
            result = result * base % modulus;
        }
        base = base * base % modulus;
        exponent >>= 1;
    }
    result as u64
}

/// DES-CBC with `key` as both key and IV, the key bits reversed as in VNC
/// authentication. `data` is a whole number of blocks.
fn des_cbc_encrypt(key: &[u8; 8], data: &mut [u8]) {
    let cipher = Des::new_from_slice(&key.map(u8::reverse_bits)).expect("DES key is always 8 bytes");
    let mut previous = *key;
    for block in data.as_chunks_mut::<8>().0 {
        for (byte, chained) in block.iter_mut().zip(previous) {
            *byte ^= chained;
        }
        cipher.encrypt_block(GenericArray::from_mut_slice(block));
        previous = *block;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pow_mod_matches_small_cases() {
        assert_eq!(pow_mod(5, 3, 13), 125 % 13);
        assert_eq!(pow_mod(2, 64, u64::MAX), 1);
        assert_eq!(pow_mod(7, 0, 1), 0);
        let prime = u64::MAX - 58;
        assert_eq!(pow_mod(3, prime - 1, prime), 1, "Fermat");
    }

    #[test]
    fn key_uses_bit_reversed_password_bytes() {
        // "password" with each byte's bits reversed, written out by hand.
        let response = vnc_auth_response("password", &[0u8; 16]);
        let block = Des::new_from_slice(&[0x0e, 0x86, 0xce, 0xce, 0xee, 0xf6, 0x4e, 0x26])
            .map(|cipher| {
                let mut block = [0u8; 8];
                cipher.encrypt_block(GenericArray::from_mut_slice(&mut block));
                block
            })
            .unwrap();
        assert_eq!(&response[..8], &block);
        assert_eq!(&response[8..], &block);
    }

    #[test]
    fn ard_refuses_credentials_that_do_not_fit_their_field() {
        let mut fill = |_: &mut [u8]| {};
        let long = "x".repeat(64);
        for (username, password) in [(long.as_str(), "senha"), ("usuario", long.as_str())] {
            let result = ard_response(2, &[23], &[5], &[3], username, password, &mut fill);
            assert!(matches!(result, Err(crate::Error::CredentialTooLong)), "{result:?}");
        }
        let fits = "x".repeat(63);
        assert!(ard_response(2, &[23], &[5], &[3], &fits, &fits, &mut fill).is_ok());
    }

    #[test]
    fn ard_refuses_a_prime_that_cannot_be_a_modulus() {
        // A zero modulus would panic in the exponentiation.
        let mut fill = |_: &mut [u8]| {};
        for prime in [&[0u8, 0][..], &[0, 1]] {
            let result = ard_response(2, prime, &[0, 5], &[3], "usuario", "senha", &mut fill);
            assert!(matches!(result, Err(crate::Error::Protocol(_))), "{result:?}");
        }
    }

    #[test]
    fn ard_public_key_is_padded_to_the_key_length() {
        // 2^3 mod 23 = 8: one significant byte in a four-byte key.
        let response = ard_response(2, &[0, 0, 0, 23], &[0, 0, 0, 5], &[3], "u", "p", &mut |_| {}).unwrap();
        assert_eq!(response.len(), 128 + 4);
        assert_eq!(&response[128..], &[0, 0, 0, 8]);
    }

    #[test]
    fn long_passwords_are_truncated_to_eight_bytes() {
        let challenge = [7u8; 16];
        assert_eq!(
            vnc_auth_response("password", &challenge),
            vnc_auth_response("password-with-suffix", &challenge)
        );
    }
}
