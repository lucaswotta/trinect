//! The changed host key: what the blocked connection showed and the rule
//! for removing the old key from Trinect's `known_hosts`.

use std::path::PathBuf;

use trinect_ssh::known_hosts::{self, Entry};

use crate::i18n::t;

/// A server that offered a key other than the recorded ones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedKey {
    pub host: String,
    pub port: u16,
    /// Algorithm and fingerprint of the key offered now.
    pub algorithm: String,
    pub offered: String,
    /// Fingerprints recorded for the host.
    pub recorded: Vec<String>,
    pub known_hosts: PathBuf,
}

impl ChangedKey {
    /// Host, port, both fingerprints and the file, for "Copy details".
    pub fn details(&self) -> String {
        t!(
            "app-key-changed-details",
            address = format!("{}:{}", self.host, self.port),
            recorded = self.recorded.join(", "),
            algorithm = self.algorithm.as_str(),
            offered = self.offered.as_str(),
            file = self.known_hosts.display().to_string()
        )
    }

    /// Removes the recorded keys of the host and returns how many lines
    /// went; the next connection then asks about the new key.
    pub fn forget(&self) -> Result<usize, String> {
        let error = |error: trinect_ssh::Error| {
            format!("{}: {}", self.known_hosts.display(), crate::failure::ssh_error(&error))
        };
        let stale = stale_entries(known_hosts::list(&self.known_hosts).map_err(error)?, self);
        // From the last line up: `remove` finds an entry by its line, which
        // a removal above would shift.
        for entry in stale.iter().rev() {
            known_hosts::remove(&self.known_hosts, entry).map_err(error)?;
        }
        Ok(stale.len())
    }
}

/// Removing the old key asks the host typed in full, as in the mockup;
/// spaces around it are forgiven.
pub fn typed_host_matches(typed: &str, host: &str) -> bool {
    typed.trim() == host
}

/// How `known_hosts` names the host: `host` on port 22, `[host]:port`
/// otherwise, the same rule OpenSSH and russh use to look it up.
fn host_pattern(host: &str, port: u16) -> String {
    match port {
        22 => host.to_string(),
        port => format!("[{host}]:{port}"),
    }
}

/// The lines naming the host, alone or in a comma list, with one of the
/// recorded fingerprints. Hashed names (`|1|...`) stay: they cannot be
/// matched without the salt, and russh does not read them either.
fn stale_entries(entries: Vec<Entry>, key: &ChangedKey) -> Vec<Entry> {
    let pattern = host_pattern(&key.host, key.port);
    entries
        .into_iter()
        .filter(|entry| entry.hosts.split(',').any(|name| name == pattern))
        .filter(|entry| key.recorded.contains(&entry.fingerprint))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ED25519: &str = "AAAAC3NzaC1lZDI1NTE5AAAAINSKVux3NS9PEytgY0RIxNQEDqCehF/hI81wELXhA8Fi";
    const OTHER: &str = "AAAAC3NzaC1lZDI1NTE5AAAAIEv/GrGndQYvpGoTrAHibMGlVcMN4bDpgdpNsigoYbM9";

    fn fingerprint(base64: &str) -> String {
        let path =
            file(&format!("fp-{}", base64[30..36].replace('/', "_")), &format!("h ssh-ed25519 {base64}\n"));
        known_hosts::list(&path).unwrap().remove(0).fingerprint
    }

    fn changed(path: PathBuf, port: u16) -> ChangedKey {
        ChangedKey {
            host: "web401".into(),
            port,
            algorithm: "ssh-ed25519".into(),
            offered: fingerprint(OTHER),
            recorded: vec![fingerprint(ED25519)],
            known_hosts: path,
        }
    }

    /// Each call writes its own file: tests run in parallel, and a shared
    /// name let one test truncate the file while another read it.
    fn file(name: &str, text: &str) -> PathBuf {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("trinect-host-key-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{name}-{}", NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        std::fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn the_typed_host_must_match_in_full() {
        assert!(typed_host_matches("web401", "web401"));
        assert!(typed_host_matches("  web401 ", "web401"));
        assert!(!typed_host_matches("", "web401"));
        assert!(!typed_host_matches("web40", "web401"));
        assert!(!typed_host_matches("WEB401", "web401"));
    }

    #[test]
    fn picks_the_lines_of_the_host_with_a_recorded_key() {
        let text = format!(
            "web401 ssh-ed25519 {ED25519}\n\
             web402,web401 ssh-ed25519 {ED25519}\n\
             web4011 ssh-ed25519 {ED25519}\n\
             web401 ssh-ed25519 {OTHER}\n\
             [web401]:2222 ssh-ed25519 {ED25519}\n\
             |1|c2FsdA==|aGFzaA== ssh-ed25519 {ED25519}\n"
        );
        let path = file("pick", &text);
        let entries = known_hosts::list(&path).unwrap();
        let on_22: Vec<String> =
            stale_entries(entries.clone(), &changed(path.clone(), 22)).into_iter().map(|e| e.hosts).collect();
        assert_eq!(on_22, ["web401", "web402,web401"]);
        let on_2222: Vec<String> =
            stale_entries(entries, &changed(path, 2222)).into_iter().map(|e| e.hosts).collect();
        assert_eq!(on_2222, ["[web401]:2222"]);
    }

    #[test]
    fn forget_removes_every_stale_line_and_keeps_the_rest() {
        let text = format!(
            "web401 ssh-ed25519 {ED25519}\n\
             web402 ssh-ed25519 {ED25519}\n\
             web402,web401 ssh-ed25519 {ED25519}\n"
        );
        let path = file("forget", &text);
        assert_eq!(changed(path.clone(), 22).forget(), Ok(2));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), format!("web402 ssh-ed25519 {ED25519}\n"));
    }
}
