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
//! In the file, `[seal]` holds the salt and `check`, and each group
//! credential its sealed `ssh_password` and `vnc_password`. The catalog
//! does not read those fields: a team file reads as any catalog, and the
//! copies kept under `teams/<id>/` never hold them.

use std::collections::BTreeMap;

use ring::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};

use crate::i18n::t;
use crate::local_vault::{KEY_LEN, ROUNDS, SALT_LEN, derive, from_hex, hex};
use crate::vault::{self, Change, Secret};

/// What `check` holds once opened.
const CHECK: &str = "trinect-team";

/// `[seal]` of a team file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seal {
    pub rounds: u32,
    pub salt: String,
    pub check: String,
}

/// The key of a team file, derived once from the team password.
pub struct TeamKey {
    key: [u8; KEY_LEN],
}

impl TeamKey {
    /// A new seal for `password`, with its key.
    pub fn create(password: &str) -> Result<(Seal, Self), String> {
        let mut salt = [0; SALT_LEN];
        SystemRandom::new().fill(&mut salt).map_err(|_| t!("local-vault-random"))?;
        let key = Self { key: derive(password, &salt, ROUNDS) };
        let check = key.seal("", "check", CHECK)?;
        Ok((Seal { rounds: ROUNDS, salt: hex(&salt), check }, key))
    }

    /// The key of `seal` for `password`; a wrong password is an error.
    pub fn open(seal: &Seal, password: &str) -> Result<Self, String> {
        let salt = from_hex(&seal.salt).filter(|salt| salt.len() == SALT_LEN).ok_or_else(damaged)?;
        let key = Self { key: derive(password, &salt, seal.rounds) };
        match key.unseal("", "check", &seal.check) {
            Ok(text) if text == CHECK => Ok(key),
            _ => Err(t!("team-seal-wrong-password")),
        }
    }

    /// `nonce:sealed`, both in hex.
    pub fn seal(&self, group: &str, field: &str, secret: &str) -> Result<String, String> {
        let mut nonce = [0; NONCE_LEN];
        SystemRandom::new().fill(&mut nonce).map_err(|_| t!("local-vault-random"))?;
        let mut bytes = secret.as_bytes().to_vec();
        self.cipher()
            .seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), aad(group, field), &mut bytes)
            .map_err(|_| t!("local-vault-random"))?;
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

/// A password opened: the vault id of its group credential, which secret
/// of it, and its value.
pub type Opened = (String, Secret, String);

/// The sealed passwords of a team file and the seal that opens them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locked {
    pub seal: Seal,
    pub sealed: Vec<Sealed>,
}

impl Locked {
    /// The seal and sealed passwords of the team file `text`; `None` when
    /// it has no seal.
    pub fn read(text: &str) -> Result<Option<Self>, String> {
        let file: SealedFile = toml::from_str(text).map_err(|error| error.to_string())?;
        let Some(seal) = file.seal else { return Ok(None) };
        let mut sealed = Vec::new();
        for (group, credential) in file.credentials {
            if credential.id.is_empty() {
                continue;
            }
            let vault_id =
                crate::catalog::GroupCredential { id: credential.id.clone(), ..Default::default() }
                    .vault_id();
            for (field, secret) in FIELDS {
                if let Some(text) = credential.fields.get(field).and_then(toml::Value::as_str) {
                    let item = Sealed {
                        group: group.clone(),
                        field,
                        vault_id: vault_id.clone(),
                        secret,
                        sealed: text.into(),
                    };
                    sealed.push(item);
                }
            }
        }
        Ok(Some(Self { seal, sealed }))
    }

    /// Every password, opened with `password`; `None` for a wrong password,
    /// which opens nothing.
    pub fn open(&self, password: &str) -> Result<Option<Vec<Opened>>, String> {
        let Ok(key) = TeamKey::open(&self.seal, password) else { return Ok(None) };
        let opened = self
            .sealed
            .iter()
            .map(|item| {
                let value = key.unseal(&item.group, item.field, &item.sealed)?;
                Ok((item.vault_id.clone(), item.secret, value))
            })
            .collect::<Result<_, String>>()?;
        Ok(Some(opened))
    }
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

/// Opens the passwords of `locked` with `typed` or, without it, with the
/// team password kept in the vault, and writes into the vault those that
/// changed. A typed password that opens them is kept for the next syncs.
pub fn unlock(team: &str, locked: &Locked, typed: Option<&str>) -> Unlock {
    unlock_in(team, locked, typed).unwrap_or_else(Unlock::Failed)
}

fn unlock_in(team: &str, locked: &Locked, typed: Option<&str>) -> Result<Unlock, String> {
    let password = match typed {
        Some(typed) => typed.to_string(),
        None => match vault::get(&team_vault(team), Secret::TeamPassword)? {
            Some(kept) => kept,
            None => return Ok(Unlock::NoPassword),
        },
    };
    let Some(opened) = locked.open(&password)? else { return Ok(Unlock::WrongPassword) };
    for (vault_id, secret, value) in opened {
        if vault::get(&vault_id, secret)?.as_deref() != Some(value.as_str()) {
            vault::apply(&vault_id, secret, &Change::Set(value))?;
        }
    }
    if typed.is_some() {
        vault::apply(&team_vault(team), Secret::TeamPassword, &Change::Set(password))?;
    }
    Ok(Unlock::Stored)
}

/// The team password of a team that left this app.
pub fn forget(team: &str) -> Result<(), String> {
    vault::apply(&team_vault(team), Secret::TeamPassword, &Change::Delete)
}

/// Seals into the table of a team file the group passwords of `secrets`,
/// by group as the file names it, and adds `[seal]`.
pub fn seal_file(
    file: &mut toml::Table,
    password: &str,
    secrets: &BTreeMap<String, Vec<(Secret, String)>>,
) -> Result<(), String> {
    let (seal, key) = TeamKey::create(password)?;
    let credentials = file.get_mut("folder_credential").and_then(toml::Value::as_table_mut);
    if let Some(credentials) = credentials {
        for (group, values) in secrets {
            let Some(credential) = credentials.get_mut(group).and_then(toml::Value::as_table_mut) else {
                continue;
            };
            for (secret, value) in values {
                let Some((field, _)) = FIELDS.iter().find(|(_, known)| known == secret) else { continue };
                credential.insert((*field).to_string(), toml::Value::String(key.seal(group, field, value)?));
            }
        }
    }
    let seal = toml::Value::try_from(&seal).map_err(|error| error.to_string())?;
    file.insert("seal".into(), seal);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{Catalog, GroupCredential};

    /// A team file with the root credential `g` sealed under `password`.
    fn sealed_file(password: &str) -> String {
        let mut catalog = Catalog::default();
        catalog.folder_credentials.insert(
            String::new(),
            GroupCredential { id: "g".into(), user: "root".into(), ..Default::default() },
        );
        let mut table: toml::Table = toml::from_str(&catalog.to_toml()).unwrap();
        let secrets =
            BTreeMap::from([(String::new(), vec![(Secret::SshPassword, "s3cret-root".to_string())])]);
        seal_file(&mut table, password, &secrets).unwrap();
        toml::to_string(&table).unwrap()
    }

    #[test]
    fn a_sealed_password_opens_with_the_team_password_only() {
        let text = sealed_file("senha da equipe");
        assert!(!text.contains("s3cret"), "{text}");
        let locked = Locked::read(&text).unwrap().expect("sealed");
        let opened = locked.open("senha da equipe").unwrap().expect("the right password");
        assert_eq!(opened, [("group-g".to_string(), Secret::SshPassword, "s3cret-root".to_string())]);
        assert_eq!(locked.open("outra").unwrap(), None);
        let catalog = Catalog::from_toml(&text).unwrap();
        assert_eq!(catalog.folder_credentials[""].user, "root", "it reads as any catalog");
        assert!(!catalog.to_toml().contains("ssh_password"), "the copies here never hold it");
    }

    #[test]
    fn a_tampered_or_moved_password_does_not_open() {
        let text = sealed_file("senha da equipe");
        let mut locked = Locked::read(&text).unwrap().unwrap();
        let mut tampered = locked.clone();
        let sealed = &mut tampered.sealed[0].sealed;
        let last = sealed.pop().unwrap();
        sealed.push(if last == '0' { '1' } else { '0' });
        assert_eq!(tampered.open("senha da equipe").unwrap_err(), t!("team-seal-damaged"));
        locked.sealed[0].group = "Loja 2".into();
        assert_eq!(locked.open("senha da equipe").unwrap_err(), t!("team-seal-damaged"));
    }

    #[test]
    fn a_file_without_seal_has_nothing_locked() {
        assert!(Locked::read(&Catalog::default().to_toml()).unwrap().is_none());
    }
}
