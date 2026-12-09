//! The HTTPS requests the app makes when the user asks: a team catalog
//! read from a URL, and the update check and its download. Certificates
//! are checked against the trust store of the system.

use std::sync::Arc;
use std::time::Duration;

/// The most a list read from a URL may hold.
pub const TEXT_LIMIT: u64 = 16 * 1024 * 1024;

fn agent(timeout: Duration) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(timeout))
        .user_agent(concat!("trinect/", env!("CARGO_PKG_VERSION")))
        .build()
        .new_agent()
}

fn failed(url: &str, error: ureq::Error) -> String {
    format!("{url}: {error}")
}

pub fn get_text(url: &str) -> Result<String, String> {
    agent(Duration::from_secs(30))
        .get(url)
        .call()
        .map_err(|error| failed(url, error))?
        .body_mut()
        .with_config()
        .limit(TEXT_LIMIT)
        .read_to_string()
        .map_err(|error| failed(url, error))
}

/// For the GitHub API, which wants its media type named.
pub fn get_json(url: &str) -> Result<serde_json::Value, String> {
    let text = agent(Duration::from_secs(30))
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|error| failed(url, error))?
        .body_mut()
        .with_config()
        .limit(TEXT_LIMIT)
        .read_to_string()
        .map_err(|error| failed(url, error))?;
    serde_json::from_str(&text).map_err(|error| format!("{url}: {error}"))
}

/// A whole file in memory, at most `limit` bytes; a package is checked
/// before it touches the disk.
pub fn get_bytes(url: &str, limit: u64) -> Result<Vec<u8>, String> {
    agent(Duration::from_secs(600))
        .get(url)
        .call()
        .map_err(|error| failed(url, error))?
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()
        .map_err(|error| failed(url, error))
}
