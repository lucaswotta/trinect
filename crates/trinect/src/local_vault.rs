//! Local vault: the secrets in a file sealed with a master password, for
//! sessions with no system vault (Linux without Secret Service, as minimal
//! sessions or a remote X display).
//!
//! The key is PBKDF2-HMAC-SHA256 of the password with a random 16-byte
//! salt; the secrets, as TOML, are sealed with ChaCha20-Poly1305 under a
//! fresh random nonce at each write, the header going in as associated
//! data. Only the derived key stays in memory, until the vault is locked
//! or the app closes; the password is not kept.
//!
//! Each read and write goes to the file, so two Trinect windows see each
//! other's secrets; a write reads the file again under the lock before
//! sealing it.

use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};

use ring::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};

use crate::i18n::t;

pub const FILE: &str = "secrets.vault";
const FORMAT: u32 = 1;
/// OWASP's figure for PBKDF2-HMAC-SHA256 (2023).
pub(crate) const ROUNDS: u32 = 600_000;
pub(crate) const SALT_LEN: usize = 16;
pub(crate) const KEY_LEN: usize = 32;
/// Shorter master passwords are refused when the vault is created.
pub const MIN_PASSWORD: usize = 8;

#[derive(Serialize, Deserialize)]
struct Sealed {
    format: u32,
    rounds: u32,
    salt: String,
    nonce: String,
    sealed: String,
}

/// The file and the key that opens it.
pub struct LocalVault {
    path: PathBuf,
    key: [u8; KEY_LEN],
    salt: [u8; SALT_LEN],
    rounds: u32,
}

impl LocalVault {
    /// Creates an empty vault at `path`, which must not exist.
    pub fn create(path: &Path, password: &str, rounds: u32) -> Result<Self, String> {
        if path.exists() {
            return Err(t!("local-vault-exists", path = path.display().to_string()));
        }
        let mut salt = [0; SALT_LEN];
        SystemRandom::new().fill(&mut salt).map_err(|_| t!("local-vault-random"))?;
        let vault = Self { path: path.to_path_buf(), key: derive(password, &salt, rounds), salt, rounds };
        vault.write(&BTreeMap::new())?;
        Ok(vault)
    }

    /// Opens the vault at `path`; a wrong password does not open it.
    pub fn unlock(path: &Path, password: &str) -> Result<Self, String> {
        let sealed = read_sealed(path)?;
        let salt: [u8; SALT_LEN] =
            from_hex(&sealed.salt).and_then(|salt| salt.try_into().ok()).ok_or_else(damaged)?;
        let vault = Self {
            path: path.to_path_buf(),
            key: derive(password, &salt, sealed.rounds),
            salt,
            rounds: sealed.rounds,
        };
        vault.open(&sealed)?;
        Ok(vault)
    }

    pub fn get(&self, account: &str) -> Result<Option<String>, String> {
        Ok(self.read()?.remove(account))
    }

    /// Sets the secret of `account`, or removes it with `None`.
    pub fn set(&self, account: &str, password: Option<&str>) -> Result<(), String> {
        let mut entries = self.read()?;
        let changed = match password {
            Some(password) => {
                entries.insert(account.to_string(), password.to_string()).as_deref() != Some(password)
            }
            None => entries.remove(account).is_some(),
        };
        if changed { self.write(&entries) } else { Ok(()) }
    }

    fn read(&self) -> Result<BTreeMap<String, String>, String> {
        let sealed = read_sealed(&self.path)?;
        // Made again with another password by another window.
        if from_hex(&sealed.salt).as_deref() != Some(self.salt.as_slice()) || sealed.rounds != self.rounds {
            return Err(t!("local-vault-replaced"));
        }
        self.open(&sealed)
    }

    fn open(&self, sealed: &Sealed) -> Result<BTreeMap<String, String>, String> {
        if sealed.format != FORMAT {
            return Err(damaged());
        }
        let nonce: [u8; NONCE_LEN] =
            from_hex(&sealed.nonce).and_then(|nonce| nonce.try_into().ok()).ok_or_else(damaged)?;
        let mut bytes = from_hex(&sealed.sealed).ok_or_else(damaged)?;
        let plain = self
            .cipher()
            .open_in_place(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(header(sealed.rounds, &self.salt)),
                &mut bytes,
            )
            .map_err(|_| t!("local-vault-wrong-password"))?;
        let text = std::str::from_utf8(plain).map_err(|_| damaged())?;
        toml::from_str(text).map_err(|_| damaged())
    }

    fn write(&self, entries: &BTreeMap<String, String>) -> Result<(), String> {
        let mut nonce = [0; NONCE_LEN];
        SystemRandom::new().fill(&mut nonce).map_err(|_| t!("local-vault-random"))?;
        let mut bytes = toml::to_string(entries).map_err(|error| error.to_string())?.into_bytes();
        self.cipher()
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(header(self.rounds, &self.salt)),
                &mut bytes,
            )
            .map_err(|_| t!("local-vault-random"))?;
        let sealed = Sealed {
            format: FORMAT,
            rounds: self.rounds,
            salt: hex(&self.salt),
            nonce: hex(&nonce),
            sealed: hex(&bytes),
        };
        let text = toml::to_string(&sealed).map_err(|error| error.to_string())?;
        crate::catalog::write_atomically(&self.path, &text)?;
        owner_only(&self.path)
    }

    fn cipher(&self) -> LessSafeKey {
        LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, &self.key).expect("a 32-byte key"))
    }
}

/// Not needed for secrecy, the file being sealed, but it keeps other users
/// from trying passwords on a copy.
fn owner_only(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .map_err(|error| format!("{}: {error}", path.display()))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

pub(crate) fn derive(password: &str, salt: &[u8], rounds: u32) -> [u8; KEY_LEN] {
    let mut key = [0; KEY_LEN];
    let rounds = NonZeroU32::new(rounds).unwrap_or(NonZeroU32::MIN);
    ring::pbkdf2::derive(ring::pbkdf2::PBKDF2_HMAC_SHA256, rounds, salt, password.as_bytes(), &mut key);
    key
}

/// What the seal covers besides the secrets: changing the rounds or the
/// salt in the file breaks it.
fn header(rounds: u32, salt: &[u8]) -> Vec<u8> {
    [b"trinect-vault".as_slice(), &FORMAT.to_le_bytes(), &rounds.to_le_bytes(), salt].concat()
}

fn read_sealed(path: &Path) -> Result<Sealed, String> {
    let text = std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    toml::from_str(&text).map_err(|_| damaged())
}

fn damaged() -> String {
    t!("local-vault-damaged")
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(crate) fn from_hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len()).step_by(2).map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok()).collect()
}

/// Where the vault of this app lives, set once at start.
static PATH: OnceLock<PathBuf> = OnceLock::new();
/// The vault while unlocked.
static OPEN: Mutex<Option<LocalVault>> = Mutex::new(None);

fn open_vault() -> MutexGuard<'static, Option<LocalVault>> {
    OPEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn init(config_dir: &Path) {
    let _ = PATH.set(config_dir.join(FILE));
}

pub fn path() -> Option<&'static Path> {
    PATH.get().map(PathBuf::as_path)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// No file: the system vault keeps the secrets.
    Absent,
    Locked,
    Unlocked,
}

pub fn status() -> Status {
    if open_vault().is_some() {
        Status::Unlocked
    } else if path().is_some_and(Path::exists) {
        Status::Locked
    } else {
        Status::Absent
    }
}

/// Whether the secrets go to the local vault rather than the system's.
pub fn in_use() -> bool {
    status() != Status::Absent
}

pub fn create_here(password: &str) -> Result<(), String> {
    let path = path().ok_or_else(|| t!("local-vault-no-folder"))?;
    *open_vault() = Some(LocalVault::create(path, password, ROUNDS)?);
    Ok(())
}

pub fn unlock_here(password: &str) -> Result<(), String> {
    let path = path().ok_or_else(|| t!("local-vault-no-folder"))?;
    *open_vault() = Some(LocalVault::unlock(path, password)?);
    Ok(())
}

pub fn lock() {
    *open_vault() = None;
}

/// Reads with the unlocked vault; a locked one says so.
pub fn with<R>(run: impl FnOnce(&LocalVault) -> Result<R, String>) -> Result<R, String> {
    match open_vault().as_ref() {
        Some(vault) => run(vault),
        None => Err(t!("local-vault-locked")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Few rounds: the tests run unoptimized.
    const TEST_ROUNDS: u32 = 10;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("trinect-local-vault-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(FILE)
    }

    #[test]
    fn keeps_secrets_sealed_and_opens_only_with_the_password() {
        let path = scratch("round-trip");
        let vault = LocalVault::create(&path, "senha mestra", TEST_ROUNDS).unwrap();
        vault.set("a1/ssh", Some("segredo-ssh")).unwrap();
        vault.set("a1/vnc", Some("segredo-vnc")).unwrap();
        vault.set("a1/vnc", None).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("segredo") && !text.contains("a1/"), "{text}");
        assert!(LocalVault::unlock(&path, "outra senha").is_err());
        let again = LocalVault::unlock(&path, "senha mestra").unwrap();
        assert_eq!(again.get("a1/ssh").unwrap().as_deref(), Some("segredo-ssh"));
        assert_eq!(again.get("a1/vnc").unwrap(), None);
        // The other window sees what this one wrote.
        again.set("b2/ssh", Some("outro")).unwrap();
        assert_eq!(vault.get("b2/ssh").unwrap().as_deref(), Some("outro"));
        assert!(LocalVault::create(&path, "senha mestra", TEST_ROUNDS).is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_changed_header_or_secret_does_not_open() {
        let path = scratch("tamper");
        LocalVault::create(&path, "senha mestra", TEST_ROUNDS).unwrap().set("a1/ssh", Some("x")).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let fewer = text.replace(&format!("rounds = {TEST_ROUNDS}"), "rounds = 9");
        std::fs::write(&path, fewer).unwrap();
        assert!(LocalVault::unlock(&path, "senha mestra").is_err());
        let mut sealed: Sealed = toml::from_str(&text).unwrap();
        let last = if sealed.sealed.ends_with('0') { '1' } else { '0' };
        sealed.sealed.pop();
        sealed.sealed.push(last);
        std::fs::write(&path, toml::to_string(&sealed).unwrap()).unwrap();
        assert!(LocalVault::unlock(&path, "senha mestra").is_err());
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn hex_round_trips() {
        assert_eq!(hex(&[0, 15, 255]), "000fff");
        assert_eq!(from_hex("000fff"), Some(vec![0, 15, 255]));
        assert_eq!(from_hex("0"), None);
        assert_eq!(from_hex("zz"), None);
    }
}
