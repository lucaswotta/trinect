//! Secrets of the catalog connections in the system vault: Secret Service
//! on Linux, Credential Manager on Windows. Calls may block (an unlock
//! prompt, D-Bus), so the app makes them off the UI thread. Once a local
//! vault was created (`local_vault`), the secrets go there instead.

use keyring::Entry;

use crate::i18n::t;

const SERVICE: &str = "trinect";
const LEGACY_SERVICE: &str = crate::migrate::LEGACY_SERVICE;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Secret {
    VncPassword,
    SshPassword,
    SshKeyPassphrase,
    /// Typed in the login prompt of a connection that inherits its group's
    /// login, for that connection only. Apart from `SshPassword`, which may
    /// hold an old copy of the group's password.
    SshOwnPassword,
    /// The password that opens the sealed group passwords of a team file;
    /// never shown nor copied with a connection.
    TeamPassword,
}

impl Secret {
    /// The secrets of the connection editor come first, in its order.
    pub const ALL: [Secret; 4] =
        [Secret::VncPassword, Secret::SshPassword, Secret::SshKeyPassphrase, Secret::SshOwnPassword];

    fn suffix(self) -> &'static str {
        match self {
            Secret::VncPassword => "vnc",
            Secret::SshPassword => "ssh",
            Secret::SshKeyPassphrase => "ssh-key",
            Secret::SshOwnPassword => "ssh-own",
            Secret::TeamPassword => "team",
        }
    }
}

/// What to do with one secret when a connection is saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Keep,
    Set(String),
    Delete,
}

/// The calls the vault answers, apart so the tests can use one in memory.
trait Store {
    fn read(&self, service: &str, account: &str) -> keyring::Result<String>;
    fn write(&self, service: &str, account: &str, password: &str) -> keyring::Result<()>;
    fn remove(&self, service: &str, account: &str) -> keyring::Result<()>;
}

/// The vault of the system.
struct System;

impl Store for System {
    fn read(&self, service: &str, account: &str) -> keyring::Result<String> {
        Entry::new(service, account)?.get_password()
    }

    fn write(&self, service: &str, account: &str, password: &str) -> keyring::Result<()> {
        Entry::new(service, account)?.set_password(password)
    }

    fn remove(&self, service: &str, account: &str) -> keyring::Result<()> {
        Entry::new(service, account)?.delete_credential()
    }
}

fn account(connection_id: &str, secret: Secret) -> String {
    format!("{connection_id}/{}", secret.suffix())
}

fn describe(error: keyring::Error) -> String {
    match error {
        // No Secret Service, or one that refused: the local vault is the
        // way out, so the message points to it.
        keyring::Error::NoStorageAccess(_) | keyring::Error::PlatformFailure(_) => {
            t!("vault-error-unavailable", error = error.to_string())
        }
        error => t!("vault-error", error = error.to_string()),
    }
}

fn remove_if_there(store: &impl Store, service: &str, account: &str) -> Result<(), String> {
    match store.remove(service, account) {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(describe(error)),
    }
}

pub fn get(connection_id: &str, secret: Secret) -> Result<Option<String>, String> {
    if crate::local_vault::in_use() {
        return crate::local_vault::with(|vault| vault.get(&account(connection_id, secret)));
    }
    get_in(&System, connection_id, secret)
}

/// A secret found only under the former service moves to the current one:
/// written there first, then removed from the former.
fn get_in(store: &impl Store, connection_id: &str, secret: Secret) -> Result<Option<String>, String> {
    let account = account(connection_id, secret);
    match store.read(SERVICE, &account) {
        Ok(password) => return Ok(Some(password)),
        Err(keyring::Error::NoEntry) => {}
        Err(error) => return Err(describe(error)),
    }
    match store.read(LEGACY_SERVICE, &account) {
        Ok(password) => {
            store.write(SERVICE, &account, &password).map_err(describe)?;
            remove_if_there(store, LEGACY_SERVICE, &account)?;
            Ok(Some(password))
        }
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(describe(error)),
    }
}

pub fn apply(connection_id: &str, secret: Secret, change: &Change) -> Result<(), String> {
    if crate::local_vault::in_use() {
        let account = account(connection_id, secret);
        return match change {
            Change::Keep => Ok(()),
            Change::Set(password) => crate::local_vault::with(|vault| vault.set(&account, Some(password))),
            Change::Delete => crate::local_vault::with(|vault| vault.set(&account, None)),
        };
    }
    apply_in(&System, connection_id, secret, change)
}

/// Setting or deleting a secret also clears a copy left under the former
/// service, which would otherwise come back on the next read.
fn apply_in(store: &impl Store, connection_id: &str, secret: Secret, change: &Change) -> Result<(), String> {
    let account = account(connection_id, secret);
    match change {
        Change::Keep => return Ok(()),
        Change::Set(password) => store.write(SERVICE, &account, password).map_err(describe)?,
        Change::Delete => remove_if_there(store, SERVICE, &account)?,
    }
    remove_if_there(store, LEGACY_SERVICE, &account)
}

pub fn delete_all(connection_id: &str) -> Result<(), String> {
    Secret::ALL.iter().try_for_each(|secret| apply(connection_id, *secret, &Change::Delete))
}

/// Copies the secrets of `from_id` that `to_id` lacks; what `to_id` has
/// stays.
pub fn copy_missing(from_id: &str, to_id: &str) -> Result<(), String> {
    for secret in Secret::ALL {
        if get(to_id, secret)?.is_none()
            && let Some(password) = get(from_id, secret)?
        {
            apply(to_id, secret, &Change::Set(password))?;
        }
    }
    Ok(())
}

/// Copies the saved secrets of a duplicated connection.
pub fn copy_all(from_id: &str, to_id: &str) -> Result<(), String> {
    for secret in Secret::ALL {
        if let Some(password) = get(from_id, secret)? {
            apply(to_id, secret, &Change::Set(password))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::cell::RefCell;
    use std::collections::BTreeMap;

    /// A vault in memory, keyed by service and account.
    #[derive(Default)]
    struct Fake(RefCell<BTreeMap<(String, String), String>>);

    impl Fake {
        fn with(entries: &[(&str, &str, &str)]) -> Self {
            let fake = Fake::default();
            for (service, account, password) in entries {
                fake.write(service, account, password).unwrap();
            }
            fake
        }

        fn entries(&self) -> Vec<(String, String, String)> {
            self.0
                .borrow()
                .iter()
                .map(|((service, account), password)| (service.clone(), account.clone(), password.clone()))
                .collect()
        }
    }

    impl Store for Fake {
        fn read(&self, service: &str, account: &str) -> keyring::Result<String> {
            self.0.borrow().get(&(service.into(), account.into())).cloned().ok_or(keyring::Error::NoEntry)
        }

        fn write(&self, service: &str, account: &str, password: &str) -> keyring::Result<()> {
            self.0.borrow_mut().insert((service.into(), account.into()), password.into());
            Ok(())
        }

        fn remove(&self, service: &str, account: &str) -> keyring::Result<()> {
            self.0
                .borrow_mut()
                .remove(&(service.into(), account.into()))
                .map(drop)
                .ok_or(keyring::Error::NoEntry)
        }
    }

    fn entry(service: &str, account: &str, password: &str) -> (String, String, String) {
        (service.into(), account.into(), password.into())
    }

    #[test]
    fn a_secret_under_the_former_service_moves_on_read() {
        let store = Fake::with(&[
            (LEGACY_SERVICE, "a1/vnc", "vnc-a1"),
            (LEGACY_SERVICE, "a1/ssh-key", "frase"),
            (LEGACY_SERVICE, "group-lojas/ssh", "ssh-lojas"),
        ]);
        assert_eq!(get_in(&store, "a1", Secret::VncPassword).unwrap().as_deref(), Some("vnc-a1"));
        assert_eq!(get_in(&store, "group-lojas", Secret::SshPassword).unwrap().as_deref(), Some("ssh-lojas"));
        assert_eq!(get_in(&store, "a1", Secret::SshPassword).unwrap(), None);
        assert_eq!(
            store.entries(),
            vec![
                entry(LEGACY_SERVICE, "a1/ssh-key", "frase"),
                entry(SERVICE, "a1/vnc", "vnc-a1"),
                entry(SERVICE, "group-lojas/ssh", "ssh-lojas"),
            ]
        );
        assert_eq!(get_in(&store, "a1", Secret::SshKeyPassphrase).unwrap().as_deref(), Some("frase"));
        assert_eq!(get_in(&store, "a1", Secret::VncPassword).unwrap().as_deref(), Some("vnc-a1"));
        assert!(store.entries().iter().all(|(service, _, _)| service == SERVICE));
    }

    #[test]
    fn the_current_service_wins_over_the_former() {
        let store = Fake::with(&[(SERVICE, "a1/vnc", "nova"), (LEGACY_SERVICE, "a1/vnc", "antiga")]);
        assert_eq!(get_in(&store, "a1", Secret::VncPassword).unwrap().as_deref(), Some("nova"));
    }

    #[test]
    fn setting_or_deleting_clears_the_former_copy() {
        let store = Fake::with(&[(LEGACY_SERVICE, "a1/vnc", "antiga"), (LEGACY_SERVICE, "a1/ssh", "ssh")]);
        apply_in(&store, "a1", Secret::VncPassword, &Change::Set("nova".into())).unwrap();
        apply_in(&store, "a1", Secret::SshPassword, &Change::Delete).unwrap();
        apply_in(&store, "a1", Secret::SshKeyPassphrase, &Change::Keep).unwrap();
        assert_eq!(store.entries(), vec![entry(SERVICE, "a1/vnc", "nova")]);
    }

    /// Like `vault_round_trip`, with a secret saved under the former
    /// service: `cargo test -p trinect -- --ignored vault`.
    #[test]
    #[ignore]
    fn vault_moves_a_former_secret() {
        let id = format!("teste-{}", crate::catalog::new_id());
        let account = account(&id, Secret::VncPassword);
        System.write(LEGACY_SERVICE, &account, "antiga").unwrap();
        assert_eq!(get(&id, Secret::VncPassword).unwrap().as_deref(), Some("antiga"));
        assert!(matches!(System.read(LEGACY_SERVICE, &account), Err(keyring::Error::NoEntry)));
        assert_eq!(System.read(SERVICE, &account).unwrap(), "antiga");
        delete_all(&id).unwrap();
        assert_eq!(get(&id, Secret::VncPassword).unwrap(), None);
    }

    /// Talks to the real vault of the session, so it only runs on demand:
    /// `cargo test -p trinect -- --ignored vault`.
    #[test]
    #[ignore = "writes to the system vault"]
    fn vault_round_trip() {
        let id = format!("teste-{}", crate::catalog::new_id());
        assert_eq!(get(&id, Secret::VncPassword).unwrap(), None);
        apply(&id, Secret::VncPassword, &Change::Set("s3gredo".into())).unwrap();
        copy_all(&id, &format!("{id}-copia")).unwrap();
        assert_eq!(get(&id, Secret::VncPassword).unwrap().as_deref(), Some("s3gredo"));
        assert_eq!(get(&format!("{id}-copia"), Secret::VncPassword).unwrap().as_deref(), Some("s3gredo"));
        apply(&id, Secret::VncPassword, &Change::Keep).unwrap();
        delete_all(&id).unwrap();
        delete_all(&format!("{id}-copia")).unwrap();
        assert_eq!(get(&id, Secret::VncPassword).unwrap(), None);
    }
}
