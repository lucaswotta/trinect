//! Trinect's own `known_hosts`, in the OpenSSH format but separate from
//! `~/.ssh/known_hosts`, so accepting a key here never changes what the
//! system `ssh` trusts.

use std::path::{Path, PathBuf};

use russh::keys::{HashAlg, PublicKey};

use crate::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostKeyStatus {
    Known,
    Unknown,
    /// The host is recorded with other keys; `recorded` holds their
    /// fingerprints.
    Changed {
        recorded: Vec<String>,
    },
}

/// `$XDG_CONFIG_HOME/trinect/known_hosts` (or `~/.config/...`) on Unix,
/// `%APPDATA%\trinect\known_hosts` on Windows.
pub fn default_path() -> Option<PathBuf> {
    let config_dir = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .filter(|dir| !dir.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::home_dir().map(|home| home.join(".config")))
    };
    config_dir.map(|dir| dir.join("trinect").join("known_hosts"))
}

/// `~/.ssh/known_hosts` of the system `ssh`, `%USERPROFILE%\.ssh\known_hosts`
/// on Windows.
pub fn system_path() -> Option<PathBuf> {
    std::env::home_dir().map(|home| home.join(".ssh").join("known_hosts"))
}

/// Any recorded key that differs from `key` counts as a change, also one of
/// another algorithm: a server that stops offering the recorded algorithm
/// is as suspicious as one that offers a new key for it.
pub fn check(path: &Path, host: &str, port: u16, key: &PublicKey) -> Result<HostKeyStatus, Error> {
    let recorded = russh::keys::known_hosts::known_host_keys_path(host, port, path)?;
    if recorded.is_empty() {
        return Ok(HostKeyStatus::Unknown);
    }
    if recorded.iter().any(|(_, recorded)| recorded.key_data() == key.key_data()) {
        return Ok(HostKeyStatus::Known);
    }
    Ok(HostKeyStatus::Changed { recorded: recorded.iter().map(|(_, key)| fingerprint(key)).collect() })
}

/// Whether the file records any key for `host` and `port`.
pub fn is_recorded(path: &Path, host: &str, port: u16) -> Result<bool, Error> {
    Ok(!russh::keys::known_hosts::known_host_keys_path(host, port, path)?.is_empty())
}

pub fn learn(path: &Path, host: &str, port: u16, key: &PublicKey) -> Result<(), Error> {
    russh::keys::known_hosts::learn_known_hosts_path(host, port, key, path)?;
    Ok(())
}

/// One host key line of the file, for the settings screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The host field as written: `host`, `[host]:port`, a comma list or a
    /// hashed `|1|...` name.
    pub hosts: String,
    pub algorithm: String,
    pub fingerprint: String,
    line: usize,
}

/// Lists the keys in the file; a missing file has none. Lines that do not
/// parse as keys (comments, markers) are skipped.
pub fn list(path: &Path) -> Result<Vec<Entry>, Error> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    Ok(parse(&text))
}

fn parse(text: &str) -> Vec<Entry> {
    text.lines()
        .enumerate()
        .filter_map(|(line, text)| {
            let mut fields = text.split_whitespace();
            let hosts = fields.next().filter(|hosts| !hosts.starts_with('#') && !hosts.starts_with('@'))?;
            let algorithm = fields.next()?;
            let key = russh::keys::parse_public_key_base64(fields.next()?).ok()?;
            Some(Entry {
                hosts: hosts.to_string(),
                algorithm: algorithm.to_string(),
                fingerprint: fingerprint(&key),
                line,
            })
        })
        .collect()
}

/// Removes the line of `entry`, if the file still has it there unchanged.
pub fn remove(path: &Path, entry: &Entry) -> Result<(), Error> {
    let text = std::fs::read_to_string(path)?;
    if !parse(&text).contains(entry) {
        return Ok(());
    }
    let kept: String = text
        .lines()
        .enumerate()
        .filter(|(line, _)| *line != entry.line)
        .map(|(_, text)| format!("{text}\n"))
        .collect();
    std::fs::write(path, kept)?;
    Ok(())
}

/// An RSA key given as modulus and exponent, such as a VNC server's in
/// RSA-AES, as the `ssh-rsa` key this file records it as.
pub fn rsa_key(modulus: &[u8], exponent: &[u8]) -> Result<PublicKey, Error> {
    use russh::keys::ssh_key::Mpint;
    use russh::keys::ssh_key::public::{KeyData, RsaPublicKey};
    let key = RsaPublicKey::new(Mpint::from_positive_bytes(exponent), Mpint::from_positive_bytes(modulus))
        .map_err(russh::keys::Error::from)?;
    Ok(PublicKey::from(KeyData::Rsa(key)))
}

pub fn fingerprint(key: &PublicKey) -> String {
    key.fingerprint(HashAlg::Sha256).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(base64: &str) -> PublicKey {
        russh::keys::parse_public_key_base64(base64).unwrap()
    }

    #[test]
    fn records_and_detects_changed_keys() {
        let dir = std::env::temp_dir().join(format!("trinect-known-hosts-{}", std::process::id()));
        let path = dir.join("known_hosts");
        let _ = std::fs::remove_dir_all(&dir);
        let first = key("AAAAC3NzaC1lZDI1NTE5AAAAINSKVux3NS9PEytgY0RIxNQEDqCehF/hI81wELXhA8Fi");
        let second = key("AAAAC3NzaC1lZDI1NTE5AAAAIEv/GrGndQYvpGoTrAHibMGlVcMN4bDpgdpNsigoYbM9");

        assert_eq!(check(&path, "ops", 22, &first).unwrap(), HostKeyStatus::Unknown);
        learn(&path, "ops", 22, &first).unwrap();
        assert_eq!(check(&path, "ops", 22, &first).unwrap(), HostKeyStatus::Known);
        assert_eq!(
            check(&path, "ops", 22, &second).unwrap(),
            HostKeyStatus::Changed { recorded: vec![fingerprint(&first)] }
        );
        // Non-default ports are separate entries, as in OpenSSH.
        assert_eq!(check(&path, "ops", 2222, &second).unwrap(), HostKeyStatus::Unknown);

        learn(&path, "ops", 2222, &second).unwrap();
        let entries = list(&path).unwrap();
        assert_eq!(
            entries.iter().map(|entry| entry.hosts.as_str()).collect::<Vec<_>>(),
            ["ops", "[ops]:2222"]
        );
        assert_eq!(entries[1].fingerprint, fingerprint(&second));
        remove(&path, &entries[0]).unwrap();
        assert_eq!(check(&path, "ops", 22, &first).unwrap(), HostKeyStatus::Unknown);
        assert_eq!(check(&path, "ops", 2222, &second).unwrap(), HostKeyStatus::Known);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn hashed_names_of_the_system_file_are_recognized() {
        let dir = std::env::temp_dir().join(format!("trinect-known-hosts-hashed-{}", std::process::id()));
        let path = dir.join("known_hosts");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let base64 = "AAAAC3NzaC1lZDI1NTE5AAAAINSKVux3NS9PEytgY0RIxNQEDqCehF/hI81wELXhA8Fi";
        // `ssh-keygen -H` lines: HMAC-SHA1 of `pdv-301.lan` and of
        // `[pdv-301.lan]:2222`, both salted with the bytes 0 to 19.
        std::fs::write(
            &path,
            format!(
                "|1|AAECAwQFBgcICQoLDA0ODxAREhM=|VaIkbUMklZLtofBfiPPBibUUD1g= ssh-ed25519 {base64}\n\
                 |1|AAECAwQFBgcICQoLDA0ODxAREhM=|KeQTVvsnfDG+J3fn7f3YFVdijdY= ssh-ed25519 {base64}\n"
            ),
        )
        .unwrap();
        let recorded = key(base64);
        assert_eq!(check(&path, "pdv-301.lan", 22, &recorded).unwrap(), HostKeyStatus::Known);
        assert_eq!(check(&path, "pdv-301.lan", 2222, &recorded).unwrap(), HostKeyStatus::Known);
        assert_eq!(check(&path, "pdv-302.lan", 22, &recorded).unwrap(), HostKeyStatus::Unknown);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
