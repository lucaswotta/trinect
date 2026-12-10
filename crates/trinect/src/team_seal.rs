//! The group passwords of a team file, sealed under the team password,
//! which reaches each person apart from the file: the file may be served
//! over plain HTTP inside the network, and an open `root` password there
//! would give every machine of the team to whoever read it.
//!
//! The construction of the local vault: the key is PBKDF2-HMAC-SHA256 of
//! the team password with a random 16-byte salt, and each password is
//! sealed with ChaCha20-Poly1305 under a fresh random nonce, with the group
//! and the field as associated data, so a sealed password cannot be moved
//! to another group of the file. `check`, a fixed text sealed the same way,
//! tells a wrong team password apart before anything is opened.
//!
//! The same key signs the whole file (HMAC-SHA256): served over plain HTTP,
//! a file changed on the way could point a machine of the team elsewhere
//! or accept any host key. `[seal]` is the last table of the file and its
//! `mac` the last line, over every line before it, so a file changed after
//! it was published, even by hand, does not read.
//!
//! In the file, `[seal]` holds the salt, `check` and `mac`, and each group
//! credential its sealed `ssh_password` and `vnc_password`. The catalog
//! does not read those fields: a team file reads as any catalog, and the
//! copies kept under `teams/<id>/` never hold them.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use ring::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use ring::hmac;
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};

use crate::i18n::t;
use crate::local_vault::{KEY_LEN, MIN_PASSWORD, ROUNDS, SALT_LEN, derive, from_hex, hex};
use crate::vault::{self, Change, Secret};

/// What `check` holds once opened.
const CHECK: &str = "trinect-team";

/// A file asking for more rounds than this would hold the app for hours
/// before telling the password is wrong.
const MAX_ROUNDS: u32 = 10 * ROUNDS;

/// `[seal]` of a team file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seal {
    pub rounds: u32,
    pub salt: String,
    pub check: String,
    /// HMAC-SHA256 of the file up to this line, the last one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mac: String,
}

/// The key of a team file, derived once from the team password.
pub struct TeamKey {
    key: [u8; KEY_LEN],
}

impl TeamKey {
    /// A new seal for `password`, with its key; `mac` is left to `sign`.
    pub fn create(password: &str) -> Result<(Seal, Self), String> {
        if password.chars().count() < MIN_PASSWORD {
            return Err(t!("team-seal-short", min = MIN_PASSWORD));
        }
        let mut salt = [0; SALT_LEN];
        SystemRandom::new().fill(&mut salt).map_err(|_| t!("local-vault-random"))?;
        let key = Self { key: derive(password, &salt, ROUNDS) };
        let check = key.seal("", "check", CHECK)?;
        Ok((Seal { rounds: ROUNDS, salt: hex(&salt), check, mac: String::new() }, key))
    }

    /// The key of `seal` for `password`; `None` for a wrong password, an
    /// error for a seal that cannot be read.
    pub fn open(seal: &Seal, password: &str) -> Result<Option<Self>, String> {
        if !(ROUNDS..=MAX_ROUNDS).contains(&seal.rounds) {
            return Err(damaged());
        }
        let salt = from_hex(&seal.salt).filter(|salt| salt.len() == SALT_LEN).ok_or_else(damaged)?;
        let key = Self { key: derive(password, &salt, seal.rounds) };
        match key.unseal("", "check", &seal.check) {
            Ok(text) if text == CHECK => Ok(Some(key)),
            _ => Ok(None),
        }
    }

    /// `nonce:sealed`, both in hex.
    pub fn seal(&self, group: &str, field: &str, secret: &str) -> Result<String, String> {
        let mut nonce = [0; NONCE_LEN];
        SystemRandom::new().fill(&mut nonce).map_err(|_| t!("local-vault-random"))?;
        let mut bytes = secret.as_bytes().to_vec();
        self.cipher()
            .seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), aad(group, field), &mut bytes)
            .map_err(|_| t!("team-seal-failed"))?;
        Ok(format!("{}:{}", hex(&nonce), hex(&bytes)))
    }

    pub fn unseal(&self, group: &str, field: &str, sealed: &str) -> Result<String, String> {
        let (nonce, bytes) = sealed.split_once(':').ok_or_else(damaged)?;
        let nonce: [u8; NONCE_LEN] =
            from_hex(nonce).and_then(|nonce| nonce.try_into().ok()).ok_or_else(damaged)?;
        let mut bytes = from_hex(bytes).ok_or_else(damaged)?;
        let plain = self
            .cipher()
            .open_in_place(Nonce::assume_unique_for_key(nonce), aad(group, field), &mut bytes)
            .map_err(|_| damaged())?;
        String::from_utf8(plain.to_vec()).map_err(|_| damaged())
    }

    fn cipher(&self) -> LessSafeKey {
        LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, &self.key).expect("a 32-byte key"))
    }

    /// A key of its own for the signature, apart from the one that seals.
    fn signer(&self) -> hmac::Key {
        let derived = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, &self.key), b"trinect-team-mac");
        hmac::Key::new(hmac::HMAC_SHA256, derived.as_ref())
    }

    fn mac(&self, signed: &str) -> String {
        hex(hmac::sign(&self.signer(), lines(signed).as_bytes()).as_ref())
    }

    fn verify(&self, signed: &str, mac: &str) -> bool {
        from_hex(mac).is_some_and(|tag| hmac::verify(&self.signer(), lines(signed).as_bytes(), &tag).is_ok())
    }
}

/// A file copied through Windows may come back with `\r\n`.
fn lines(text: &str) -> String {
    text.replace("\r\n", "\n")
}

fn aad(group: &str, field: &str) -> Aad<Vec<u8>> {
    Aad::from([b"trinect-team\0".as_slice(), group.as_bytes(), b"\0", field.as_bytes()].concat())
}

fn damaged() -> String {
    t!("team-seal-damaged")
}

/// The fields of a group credential that hold a sealed password.
const FIELDS: [(&str, Secret); 2] =
    [("ssh_password", Secret::SshPassword), ("vnc_password", Secret::VncPassword)];

/// The part of a team file this module reads.
#[derive(Deserialize)]
struct SealedFile {
    seal: Option<Seal>,
    #[serde(default, rename = "folder_credential")]
    credentials: BTreeMap<String, SealedCredential>,
}

#[derive(Deserialize)]
struct SealedCredential {
    #[serde(default)]
    id: String,
    #[serde(flatten)]
    fields: BTreeMap<String, toml::Value>,
}

/// One sealed password of a team file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sealed {
    /// The group, as the team file names it.
    group: String,
    field: &'static str,
    /// Where it goes in the vault: the vault id of the group credential.
    pub vault_id: String,
    pub secret: Secret,
    sealed: String,
}

/// What the vault gets from a team file once its passwords open.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Opened {
    /// Each password opened, by the vault id of its group credential.
    pub set: Vec<(String, Secret, String)>,
    /// The passwords of a group credential that the file no longer seals:
    /// an old copy in the vault would go on logging in.
    pub clear: Vec<(String, Secret)>,
}

/// The sealed passwords of a team file and the seal that opens them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locked {
    pub seal: Seal,
    pub sealed: Vec<Sealed>,
    /// The fields each group credential of the file leaves unsealed.
    unsealed: Vec<(String, Secret)>,
    /// The text `seal.mac` signs.
    signed: String,
}

impl Locked {
    /// The seal and sealed passwords of the file `text` of team `team`;
    /// `None` when it has no seal. A credential of a team goes to the
    /// vault under `team::credential_id`, apart from one of the same id
    /// elsewhere; that of a file imported as a copy, under its own id.
    pub fn read(team: Option<&str>, text: &str) -> Result<Option<Self>, String> {
        let file: SealedFile = toml::from_str(text).map_err(|error| error.to_string())?;
        let Some(seal) = file.seal else { return Ok(None) };
        let signed = signed_part(text, &seal.mac).ok_or_else(|| t!("team-seal-tampered"))?.to_string();
        let (mut sealed, mut unsealed) = (Vec::new(), Vec::new());
        for (group, credential) in file.credentials {
            if credential.id.is_empty() {
                continue;
            }
            let id = match team {
                Some(team) => crate::team::credential_id(team, &credential.id),
                None => credential.id.clone(),
            };
            let vault_id = crate::catalog::GroupCredential { id, ..Default::default() }.vault_id();
            for (field, secret) in FIELDS {
                match credential.fields.get(field).and_then(toml::Value::as_str) {
                    Some(text) => sealed.push(Sealed {
                        group: group.clone(),
                        field,
                        vault_id: vault_id.clone(),
                        secret,
                        sealed: text.into(),
                    }),
                    None => unsealed.push((vault_id.clone(), secret)),
                }
            }
        }
        Ok(Some(Self { seal, sealed, unsealed, signed }))
    }

    /// Every password, opened with `password`; `None` for a wrong password,
    /// which opens nothing. A file changed after it was published is an
    /// error.
    pub fn open(&self, password: &str) -> Result<Option<Opened>, String> {
        let Some(key) = TeamKey::open(&self.seal, password)? else { return Ok(None) };
        if !key.verify(&self.signed, &self.seal.mac) {
            return Err(t!("team-seal-tampered"));
        }
        let set = self
            .sealed
            .iter()
            .map(|item| {
                let value = key.unseal(&item.group, item.field, &item.sealed)?;
                Ok((item.vault_id.clone(), item.secret, value))
            })
            .collect::<Result<_, String>>()?;
        Ok(Some(Opened { set, clear: self.unsealed.clone() }))
    }
}

/// The text before the last line, which must be `mac = "<mac>"`.
fn signed_part<'a>(text: &'a str, mac: &str) -> Option<&'a str> {
    let body = text.trim_end();
    let (signed, last) = body.rsplit_once('\n')?;
    (!mac.is_empty() && last.trim() == format!("mac = \"{mac}\"")).then(|| &text[..signed.len() + 1])
}

/// Signs the team file `body` with `key`: `seal` goes after it as the last
/// table, its `mac` the last line.
pub fn sign(body: &str, seal: &Seal, key: &TeamKey) -> Result<String, String> {
    let seal = Seal { mac: String::new(), ..seal.clone() };
    let table = toml::to_string(&seal).map_err(|error| error.to_string())?;
    let signed = format!("{}\n\n[seal]\n{table}", body.trim_end());
    let mac = key.mac(&signed);
    Ok(format!("{signed}mac = \"{mac}\"\n"))
}

/// What became of the sealed passwords of a team file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unlock {
    /// In the vault, as group credentials typed by hand.
    Stored,
    /// No team password in the vault yet.
    NoPassword,
    /// The team password opens no more: it changed in the file.
    WrongPassword,
    Failed(String),
}

/// Vault id of the team password of team `id`.
fn team_vault(id: &str) -> String {
    format!("team-{id}")
}

/// Teams removed in this run: a sync or a password typed for one of them,
/// still running when it left, writes nothing into the vault after
/// `forget` cleaned it. Team ids are never reused.
static FORGOTTEN: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// Opens the passwords of `locked` with `typed` or, without it, with the
/// team password kept in the vault, and writes into the vault those that
/// changed. A typed password that opens them is kept for the next syncs.
/// `None` for a file without seal of a team that never had one: a file
/// that comes without it after the team password was kept is refused, as
/// a file whose seal was taken off on the way.
pub fn unlock(team: &str, locked: Option<&Locked>, typed: Option<&str>) -> Option<Unlock> {
    unlock_in(team, locked, typed).unwrap_or_else(|error| Some(Unlock::Failed(error)))
}

fn unlock_in(team: &str, locked: Option<&Locked>, typed: Option<&str>) -> Result<Option<Unlock>, String> {
    let kept = || vault::get(&team_vault(team), Secret::TeamPassword);
    let Some(locked) = locked else {
        return Ok(kept()?.map(|_| Unlock::Failed(t!("team-seal-missing"))));
    };
    let password = match typed {
        Some(typed) => typed.to_string(),
        None => match kept()? {
            Some(kept) => kept,
            None => return Ok(Some(Unlock::NoPassword)),
        },
    };
    let Some(opened) = locked.open(&password)? else { return Ok(Some(Unlock::WrongPassword)) };
    store(team, typed, &opened)?;
    Ok(Some(Unlock::Stored))
}

/// Puts in the vault the group passwords of a file imported as a copy;
/// the team password is not kept, the file is read once.
pub fn store_copy(locked: &Locked, password: &str) -> Unlock {
    let stored = || -> Result<Unlock, String> {
        let Some(opened) = locked.open(password)? else { return Ok(Unlock::WrongPassword) };
        for (vault_id, secret, value) in opened.set {
            if vault::get(&vault_id, secret)?.as_deref() != Some(value.as_str()) {
                vault::apply(&vault_id, secret, &Change::Set(value))?;
            }
        }
        Ok(Unlock::Stored)
    };
    stored().unwrap_or_else(Unlock::Failed)
}

fn store(team: &str, typed: Option<&str>, opened: &Opened) -> Result<(), String> {
    // Held while writing, so `forget` cleans after the last write.
    let forgotten = FORGOTTEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if forgotten.contains(team) {
        return Ok(());
    }
    for (vault_id, secret, value) in &opened.set {
        if vault::get(vault_id, *secret)?.as_deref() != Some(value.as_str()) {
            vault::apply(vault_id, *secret, &Change::Set(value.clone()))?;
        }
    }
    for (vault_id, secret) in &opened.clear {
        vault::apply(vault_id, *secret, &Change::Delete)?;
    }
    if let Some(typed) = typed {
        vault::apply(&team_vault(team), Secret::TeamPassword, &Change::Set(typed.to_string()))?;
    }
    Ok(())
}

/// The team password and the group passwords `vault_ids` of a team that
/// left this app.
pub fn forget(team: &str, vault_ids: &[String]) -> Result<(), String> {
    let mut forgotten = FORGOTTEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    forgotten.insert(team.to_string());
    vault::apply(&team_vault(team), Secret::TeamPassword, &Change::Delete)?;
    for vault_id in vault_ids {
        for (_, secret) in FIELDS {
            vault::apply(vault_id, secret, &Change::Delete)?;
        }
    }
    Ok(())
}

/// Seals into the table of a team file the group passwords of `secrets`,
/// by group as the file names it, under `key`.
pub fn seal_passwords(
    file: &mut toml::Table,
    key: &TeamKey,
    secrets: &BTreeMap<String, Vec<(Secret, String)>>,
) -> Result<(), String> {
    let Some(credentials) = file.get_mut("folder_credential").and_then(toml::Value::as_table_mut) else {
        return Ok(());
    };
    for (group, values) in secrets {
        let Some(credential) = credentials.get_mut(group).and_then(toml::Value::as_table_mut) else {
            continue;
        };
        for (secret, value) in values {
            let Some((field, _)) = FIELDS.iter().find(|(_, known)| known == secret) else { continue };
            credential.insert((*field).to_string(), toml::Value::String(key.seal(group, field, value)?));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{Catalog, GroupCredential};

    /// A team file with the root credential `g` sealed under `password`,
    /// and the credential `h` of `Loja 2` without passwords.
    fn sealed_file(password: &str) -> String {
        let mut catalog = Catalog::default();
        catalog.folder_credentials.insert(
            String::new(),
            GroupCredential { id: "g".into(), user: "root".into(), ..Default::default() },
        );
        catalog.folder_credentials.insert(
            "Loja 2".into(),
            GroupCredential { id: "h".into(), user: "suporte".into(), ..Default::default() },
        );
        let mut table: toml::Table = toml::from_str(&catalog.to_toml()).unwrap();
        let secrets =
            BTreeMap::from([(String::new(), vec![(Secret::SshPassword, "s3cret-root".to_string())])]);
        let (seal, key) = TeamKey::create(password).unwrap();
        seal_passwords(&mut table, &key, &secrets).unwrap();
        sign(&toml::to_string(&table).unwrap(), &seal, &key).unwrap()
    }

    #[test]
    fn a_sealed_password_opens_with_the_team_password_only() {
        let text = sealed_file("senha da equipe");
        assert!(!text.contains("s3cret"), "{text}");
        let locked = Locked::read(Some("n2"), &text).unwrap().expect("sealed");
        let opened = locked.open("senha da equipe").unwrap().expect("the right password");
        assert_eq!(opened.set, [("group-n2-g".to_string(), Secret::SshPassword, "s3cret-root".to_string())]);
        assert_eq!(locked.open("outra senha").unwrap(), None);
        let catalog = Catalog::from_toml(&text).unwrap();
        assert_eq!(catalog.folder_credentials[""].user, "root", "it reads as any catalog");
        assert!(!catalog.to_toml().contains("ssh_password"), "the copies here never hold it");
    }

    #[test]
    fn a_tampered_or_moved_password_does_not_open() {
        let text = sealed_file("senha da equipe");
        let mut locked = Locked::read(Some("n2"), &text).unwrap().unwrap();
        let mut tampered = locked.clone();
        let sealed = &mut tampered.sealed[0].sealed;
        let last = sealed.pop().unwrap();
        sealed.push(if last == '0' { '1' } else { '0' });
        assert_eq!(tampered.open("senha da equipe").unwrap_err(), t!("team-seal-damaged"));
        locked.sealed[0].group = "Loja 2".into();
        assert_eq!(locked.open("senha da equipe").unwrap_err(), t!("team-seal-damaged"));
    }

    #[test]
    fn a_file_changed_after_it_was_published_does_not_open() {
        let text = sealed_file("senha da equipe");
        assert!(text.trim_end().lines().last().unwrap().starts_with("mac = "), "{text}");
        // The host or the host keys of a machine, the id of a credential:
        // anything changed on the way is refused, not only the passwords.
        for (from, to) in [("user = \"root\"", "user = \"outro\""), ("id = \"g\"", "id = \"x\"")] {
            let changed = text.replacen(from, to, 1);
            assert_ne!(changed, text);
            let locked = Locked::read(Some("n2"), &changed).unwrap().unwrap();
            assert_eq!(locked.open("senha da equipe").unwrap_err(), t!("team-seal-tampered"));
        }
        let appended = format!("{text}[folder_credential.Extra]\nid = \"x\"\nuser = \"root\"\n");
        assert_eq!(Locked::read(Some("n2"), &appended).unwrap_err(), t!("team-seal-tampered"));
        let windows = text.replace('\n', "\r\n");
        let locked = Locked::read(Some("n2"), &windows).unwrap().unwrap();
        assert!(locked.open("senha da equipe").unwrap().is_some(), "line ends of Windows");
    }

    #[test]
    fn a_credential_the_file_no_longer_seals_is_cleared() {
        let locked = Locked::read(Some("n2"), &sealed_file("senha da equipe")).unwrap().unwrap();
        let opened = locked.open("senha da equipe").unwrap().unwrap();
        assert_eq!(
            opened.clear,
            [
                ("group-n2-g".to_string(), Secret::VncPassword),
                ("group-n2-h".to_string(), Secret::SshPassword),
                ("group-n2-h".to_string(), Secret::VncPassword),
            ]
        );
    }

    #[test]
    fn a_short_team_password_is_refused() {
        let short = "a".repeat(MIN_PASSWORD - 1);
        assert_eq!(TeamKey::create(&short).err(), Some(t!("team-seal-short", min = MIN_PASSWORD)));
        assert!(TeamKey::create(&"a".repeat(MIN_PASSWORD)).is_ok());
    }

    #[test]
    fn a_seal_out_of_bounds_is_damaged_not_a_wrong_password() {
        let (seal, _) = TeamKey::create("senha da equipe").unwrap();
        for bad in [
            Seal { rounds: MAX_ROUNDS + 1, ..seal.clone() },
            Seal { rounds: 1, ..seal.clone() },
            Seal { salt: "zz".into(), ..seal.clone() },
        ] {
            assert_eq!(TeamKey::open(&bad, "senha da equipe").err(), Some(damaged()));
        }
        assert!(TeamKey::open(&seal, "outra senha").unwrap().is_none());
    }

    #[test]
    fn a_file_without_seal_has_nothing_locked() {
        assert!(Locked::read(Some("n2"), &Catalog::default().to_toml()).unwrap().is_none());
    }
}
