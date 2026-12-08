//! VeNCrypt security type 19: TLS around the usual VNC authentication.

use std::sync::Arc;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{
    CryptoProvider, WebPkiSupportedAlgorithms, verify_tls12_signature, verify_tls13_signature,
};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_rustls::TlsConnector;

use crate::client::{Config, Error, Transport, vnc_auth};

const TLS_NONE: u32 = 257;
const TLS_VNC: u32 = 258;
const TLS_PLAIN: u32 = 259;
const X509_NONE: u32 = 260;
const X509_VNC: u32 = 261;
const X509_PLAIN: u32 = 262;

#[derive(Debug, Clone, Default)]
pub struct TlsConfig {
    /// Name checked against the server certificate in the X509 subtypes,
    /// usually the host the user typed.
    pub server_name: Option<String>,
    /// PEM certificates trusted for the X509 subtypes. Without them only the
    /// TLS subtypes, which do not authenticate the server, are used.
    pub ca_pem: Option<Vec<u8>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InnerAuth {
    None,
    Vnc,
    Plain,
}

fn subtype(x509: bool, auth: InnerAuth) -> u32 {
    match (x509, auth) {
        (false, InnerAuth::None) => TLS_NONE,
        (false, InnerAuth::Vnc) => TLS_VNC,
        (false, InnerAuth::Plain) => TLS_PLAIN,
        (true, InnerAuth::None) => X509_NONE,
        (true, InnerAuth::Vnc) => X509_VNC,
        (true, InnerAuth::Plain) => X509_PLAIN,
    }
}

fn subtype_name(code: u32) -> &'static str {
    match code {
        TLS_NONE => "TLSNone",
        TLS_VNC => "TLSVnc",
        TLS_PLAIN => "TLSPlain",
        X509_NONE => "X509None",
        X509_VNC => "X509Vnc",
        X509_PLAIN => "X509Plain",
        _ => "unknown",
    }
}

/// Picks the subtype: X509 before TLS when a CA is configured, and the
/// strongest inner authentication the configured credentials allow. Plain
/// sends the password as is, so it runs only inside X509, where the CA
/// proves who receives it; under TLS anyone in the path can present a
/// certificate of their own. `x509_only` leaves the TLS subtypes out.
fn choose(offered: &[u32], config: &Config, x509_only: bool) -> Result<(bool, InnerAuth), Error> {
    let has_ca = config.tls.ca_pem.is_some();
    let families: &[bool] = match (has_ca, x509_only) {
        (true, true) => &[true],
        (true, false) => &[true, false],
        (false, _) => &[false],
    };
    let mut auths = Vec::new();
    if config.username.is_some() && config.password.is_some() {
        auths.push(InnerAuth::Plain);
    }
    if config.password.is_some() {
        auths.push(InnerAuth::Vnc);
    }
    auths.push(InnerAuth::None);
    for &x509 in families {
        for &auth in &auths {
            if (x509 || auth != InnerAuth::Plain) && offered.contains(&subtype(x509, auth)) {
                return Ok((x509, auth));
            }
        }
    }
    let wants_credentials =
        offered.iter().any(|code| *code == TLS_VNC || (has_ca && matches!(*code, X509_VNC | X509_PLAIN)));
    let only_x509 = offered.iter().all(|code| matches!(*code, X509_NONE | X509_VNC | X509_PLAIN));
    let any_x509 = offered.iter().any(|code| matches!(*code, X509_NONE | X509_VNC | X509_PLAIN));
    Err(if x509_only && !any_x509 {
        Error::EncryptionWithdrawn(offered.to_vec())
    } else if only_x509 && !has_ca {
        Error::CaRequired
    } else if wants_credentials {
        Error::PasswordRequired
    } else if offered.contains(&TLS_PLAIN) {
        Error::PlainWithoutCa
    } else {
        Error::NoSupportedSecurity(offered.to_vec())
    })
}

/// Runs the VeNCrypt negotiation, the TLS handshake and the inner
/// authentication, returning the encrypted stream before SecurityResult,
/// the subtype name and whether the CA verified the server certificate.
pub(crate) async fn negotiate(
    mut stream: Box<dyn Transport>,
    config: &Config,
    x509_only: bool,
) -> Result<(Box<dyn Transport>, &'static str, bool), Error> {
    let major = stream.read_u8().await?;
    let minor = stream.read_u8().await?;
    if (major, minor) < (0, 2) {
        return Err(Error::Protocol(format!("VeNCrypt {major}.{minor} is not supported")));
    }
    stream.write_all(&[0, 2]).await?;
    stream.flush().await?;
    if stream.read_u8().await? != 0 {
        return Err(Error::Protocol("server refused VeNCrypt 0.2".into()));
    }
    let count = stream.read_u8().await?;
    let mut offered = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        offered.push(stream.read_u32().await?);
    }
    let (x509, auth) = choose(&offered, config, x509_only)?;
    let chosen = subtype(x509, auth);
    stream.write_u32(chosen).await?;
    stream.flush().await?;
    if stream.read_u8().await? != 1 {
        return Err(Error::Refused(format!("server rejected VeNCrypt {}", subtype_name(chosen))));
    }

    let tls_config = client_config(x509, config)?;
    let server_name = config.tls.server_name.clone().unwrap_or_else(|| "localhost".into());
    let server_name = ServerName::try_from(server_name)
        .map_err(|error| Error::Tls(format!("invalid server name: {error}")))?;
    let mut tls =
        TlsConnector::from(Arc::new(tls_config)).connect(server_name, stream).await.map_err(|error| {
            match tls_error(error) {
                Error::Tls(reason) if !x509 && reason.contains("HandshakeFailure") => {
                    Error::AnonymousTls(subtype_name(chosen).into())
                }
                other => other,
            }
        })?;

    match auth {
        InnerAuth::None => {}
        InnerAuth::Vnc => vnc_auth(&mut tls, config.password.as_deref()).await?,
        InnerAuth::Plain => {
            let user = config.username.as_deref().unwrap_or_default().as_bytes();
            let password = config.password.as_deref().unwrap_or_default().as_bytes();
            let mut message = Vec::with_capacity(8 + user.len() + password.len());
            message.extend_from_slice(&(user.len() as u32).to_be_bytes());
            message.extend_from_slice(&(password.len() as u32).to_be_bytes());
            message.extend_from_slice(user);
            message.extend_from_slice(password);
            tls.write_all(&message).await?;
        }
    }
    Ok((Box::new(tls), subtype_name(chosen), x509))
}

/// Certificate and handshake failures will not fix themselves on retry, so
/// they leave the I/O error class.
fn tls_error(error: std::io::Error) -> Error {
    match error.get_ref().and_then(|inner| inner.downcast_ref::<rustls::Error>()) {
        Some(tls @ rustls::Error::InvalidCertificate(_)) => Error::CertificateRejected(tls.to_string()),
        Some(tls) => Error::Tls(tls.to_string()),
        None => Error::Io(error),
    }
}

fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

fn client_config(x509: bool, config: &Config) -> Result<ClientConfig, Error> {
    let provider = provider();
    let builder = ClientConfig::builder_with_provider(Arc::clone(&provider))
        .with_safe_default_protocol_versions()
        .map_err(|error| Error::Tls(error.to_string()))?;
    let tls_config = if x509 {
        let pem = config.tls.ca_pem.as_deref().unwrap_or_default();
        let mut roots = RootCertStore::empty();
        for certificate in CertificateDer::pem_slice_iter(pem) {
            let certificate = certificate.map_err(|error| Error::InvalidCa(error.to_string()))?;
            roots.add(certificate).map_err(|error| Error::InvalidCa(error.to_string()))?;
        }
        if roots.is_empty() {
            return Err(Error::InvalidCa("no certificate in the PEM".into()));
        }
        builder.with_root_certificates(roots).with_no_client_auth()
    } else {
        builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Unauthenticated(
                provider.signature_verification_algorithms,
            )))
            .with_no_client_auth()
    };
    Ok(tls_config)
}

/// The TLS subtypes encrypt without authenticating the server, by
/// definition. The handshake signature is still checked so the session key
/// belongs to whoever holds the presented certificate.
#[derive(Debug)]
struct Unauthenticated(WebPkiSupportedAlgorithms);

impl ServerCertVerifier for Unauthenticated {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.0)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.0)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(username: Option<&str>, password: Option<&str>, ca: bool) -> Config {
        Config {
            username: username.map(Into::into),
            password: password.map(Into::into),
            tls: TlsConfig { server_name: None, ca_pem: ca.then(Vec::new) },
            ..Config::default()
        }
    }

    #[test]
    fn prefers_x509_with_ca_and_strongest_auth() {
        let all = [TLS_NONE, TLS_VNC, TLS_PLAIN, X509_NONE, X509_VNC, X509_PLAIN];
        let chosen =
            |config: &Config| choose(&all, config, false).map(|(x509, auth)| subtype(x509, auth)).ok();
        assert_eq!(chosen(&config(None, Some("p"), true)), Some(X509_VNC));
        assert_eq!(chosen(&config(Some("u"), Some("p"), true)), Some(X509_PLAIN));
        assert_eq!(chosen(&config(None, Some("p"), false)), Some(TLS_VNC));
        assert_eq!(chosen(&config(None, None, false)), Some(TLS_NONE));
    }

    #[test]
    fn explains_missing_ca_or_password() {
        assert!(matches!(
            choose(&[X509_VNC], &config(None, Some("p"), false), false),
            Err(Error::CaRequired)
        ));
        assert!(matches!(
            choose(&[TLS_VNC], &config(None, None, false), false),
            Err(Error::PasswordRequired)
        ));
        assert!(matches!(
            choose(&[TLS_PLAIN], &config(Some("u"), Some("p"), true), false),
            Err(Error::PlainWithoutCa)
        ));
    }

    #[test]
    fn plain_runs_only_inside_x509() {
        let both = config(Some("u"), Some("p"), false);
        let chosen = |offered: &[u32], config: &Config| {
            choose(offered, config, false).map(|(x509, auth)| subtype(x509, auth)).ok()
        };
        assert_eq!(chosen(&[TLS_PLAIN, TLS_VNC, TLS_NONE], &both), Some(TLS_VNC));
        assert_eq!(chosen(&[TLS_PLAIN, TLS_NONE], &both), Some(TLS_NONE));
        assert!(matches!(choose(&[TLS_PLAIN], &both, false), Err(Error::PlainWithoutCa)));
        assert_eq!(chosen(&[TLS_PLAIN, X509_PLAIN], &config(Some("u"), Some("p"), true)), Some(X509_PLAIN));
    }

    #[test]
    fn x509_only_leaves_the_tls_subtypes_out() {
        let config = config(None, Some("p"), true);
        assert!(matches!(choose(&[TLS_VNC, TLS_NONE], &config, true), Err(Error::EncryptionWithdrawn(_))));
        let chosen = choose(&[TLS_VNC, X509_NONE], &config, true).map(|(x509, auth)| subtype(x509, auth));
        assert_eq!(chosen.ok(), Some(X509_NONE));
    }
}
