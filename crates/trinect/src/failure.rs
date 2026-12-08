//! A session tab that did not open or lost its connection for good: the
//! tab stays, with the cause and the ways out, instead of closing.

use crate::i18n::t;

/// How the session ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Never opened: login, host key, timeout or the vault.
    Open,
    /// Opened and then lost, with the tries over or stopped.
    Lost,
}

pub struct Failure {
    pub stage: Stage,
    /// The message of the SSH or VNC library, shown as it came.
    pub reason: String,
    /// Local time of the failure, `HH:MM:SS`.
    pub at: String,
}

impl Failure {
    pub fn new(stage: Stage, reason: String) -> Self {
        Self { stage, reason, at: clock() }
    }

    /// The text of "Copy details": what failed, the message and when.
    pub fn details(&self, name: &str) -> String {
        format!("{}\n{}\n{}", self.title(name), self.reason, t!("failure-at", time = self.at.as_str()))
    }

    pub fn title(&self, name: &str) -> String {
        match self.stage {
            Stage::Open => t!("failure-open-title", name = name),
            Stage::Lost => t!("failure-lost-title", name = name),
        }
    }
}

/// The VNC library's error in the user's language. Details that come from
/// the server or from the TLS and I/O layers stay as they came, inside a
/// sentence that says what failed.
pub fn vnc_error(error: &trinect_rfb::Error) -> String {
    use trinect_rfb::Error;
    match error {
        Error::Io(error) => match error.kind() {
            std::io::ErrorKind::ConnectionRefused => t!("vnc-error-connection-refused"),
            std::io::ErrorKind::UnexpectedEof
            | std::io::ErrorKind::ConnectionReset
            | std::io::ErrorKind::ConnectionAborted
            | std::io::ErrorKind::BrokenPipe => t!("vnc-error-closed"),
            _ => t!("vnc-error-io", error = error.to_string()),
        },
        Error::NotRfb(greeting) => {
            t!("vnc-error-not-rfb", greeting = greeting.trim_ascii().escape_ascii().to_string())
        }
        Error::Refused(reason) => t!("vnc-error-refused", reason = reason.as_str()),
        Error::NoSupportedSecurity(offered) if error.is_proprietary_security() => {
            proprietary_security(offered)
        }
        Error::NoSupportedSecurity(offered) => t!("vnc-error-no-security", types = security_types(offered)),
        Error::PasswordRequired => t!("vnc-error-password-required"),
        Error::UsernameRequired => t!("vnc-username-required"),
        Error::AuthFailed(reason) if reason.is_empty() => t!("vnc-error-auth-failed"),
        Error::AuthFailed(reason) => t!("vnc-error-auth-failed-reason", reason = reason.as_str()),
        Error::CredentialTooLong => t!("vnc-error-credential-too-long"),
        Error::Tls(detail) => t!("vnc-error-tls", detail = detail.as_str()),
        Error::CaRequired => t!("vnc-error-ca-required"),
        Error::InvalidCa(detail) => t!("vnc-error-invalid-ca", detail = detail.as_str()),
        Error::CertificateRejected(detail) => t!("vnc-error-certificate-rejected", detail = detail.as_str()),
        Error::PlainWithoutCa => t!("vnc-error-plain-without-ca"),
        Error::AnonymousTls(subtype) => t!("vnc-error-anonymous-tls", subtype = subtype.as_str()),
        Error::Timeout => t!("vnc-error-timeout"),
        Error::Protocol(detail) => t!("vnc-error-protocol", detail = detail.as_str()),
        Error::UntrustedServerKey(_) => t!("vnc-server-key-untrusted"),
        Error::RsaAesWithdrawn(offered) => t!("vnc-error-rsa-aes-withdrawn", types = security_types(offered)),
        Error::EncryptionWithdrawn(_) => t!("vnc-error-encryption-withdrawn"),
        Error::MsLogonWithoutPrivateLink => t!("vnc-error-ms-logon-without-tunnel"),
    }
}

/// The SSH library's error in the user's language. Details from the server,
/// the network and the key parser stay as they came.
pub fn ssh_error(error: &trinect_ssh::Error) -> String {
    use trinect_ssh::Error;
    match error {
        Error::Io(error) => error.to_string(),
        Error::Ssh(error) => format!("SSH: {error}"),
        Error::Sftp(error) => format!("SFTP: {error}"),
        Error::Key(error) => t!("ssh-error-key", error = error.to_string()),
        Error::KeyNeedsPassphrase => t!("ssh-error-key-needs-passphrase"),
        Error::Timeout(address) => t!("ssh-error-timeout", address = address.as_str()),
        Error::HostKeyChanged { host, offered, recorded, .. } => t!(
            "ssh-error-host-key-changed",
            host = host.as_str(),
            offered = offered.as_str(),
            recorded = recorded.join(", ")
        ),
        Error::HostKeyRejected(host) => t!("ssh-error-host-key-rejected", host = host.as_str()),
        Error::HostCertificate => t!("ssh-error-host-certificate"),
        Error::NoKnownHostsPath => t!("ssh-error-no-known-hosts"),
        Error::Refused(what) => t!("ssh-error-refused", what = what.as_str()),
        Error::Jump { via, source } => t!("ssh-error-jump", via = via.as_str(), error = ssh_error(source)),
        Error::PortInUse(port) => t!("ssh-error-port-in-use", port = port.to_string()),
        Error::AuthFailed { user, tried } => t!(
            "ssh-error-auth-failed",
            user = user.as_str(),
            tried = tried.iter().map(ssh_attempt).collect::<Vec<_>>().join("; ")
        ),
    }
}

fn ssh_attempt(attempt: &trinect_ssh::Attempt) -> String {
    use trinect_ssh::Attempt;
    match attempt {
        Attempt::AgentNotSet => t!("ssh-attempt-agent-not-set"),
        Attempt::AgentUnavailable(reason) => t!("ssh-attempt-agent-unavailable", reason = reason.as_str()),
        Attempt::KeyUnreadable { path, reason } => {
            t!("ssh-attempt-key-unreadable", path = path.display().to_string(), reason = reason.as_str())
        }
        Attempt::KeyRefused(path) => t!("ssh-attempt-key-refused", path = path.display().to_string()),
        Attempt::PasswordRefused => t!("ssh-attempt-password-refused"),
        Attempt::KeyboardInteractiveRefused => t!("ssh-attempt-keyboard-interactive-refused"),
        Attempt::AgentKeysRefused => t!("ssh-attempt-agent-keys-refused"),
        Attempt::EndedByServer => t!("ssh-attempt-ended-by-server"),
        Attempt::NoCredentials => t!("ssh-attempt-no-credentials"),
    }
}

fn security_types(offered: &[u32]) -> String {
    offered.iter().map(u32::to_string).collect::<Vec<_>>().join(", ")
}

/// A server that offers only RealVNC's own authentication.
pub fn proprietary_security(offered: &[u32]) -> String {
    t!("vnc-proprietary-security", types = security_types(offered))
}

/// What kept a screen from opening, short enough for a cell of the wall.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// The VNC server took the connection and did not answer in time, or
    /// did not take it.
    VncNoReply,
    /// The VNC server ended a session that was open.
    Closed,
    PasswordMissing,
    PasswordRefused,
    /// The VNC password inherited from a group credential was refused.
    GroupPasswordRefused,
    SshLogin,
    /// SSH host key or RSA-AES server key refused or changed.
    HostKey,
    /// The host itself is out of reach: no route or no answer to SSH.
    NoRoute,
    Other,
}

impl Reason {
    pub fn of_vnc(error: &trinect_rfb::Error) -> Self {
        use trinect_rfb::Error;
        match error {
            Error::Io(error) => match error.kind() {
                std::io::ErrorKind::HostUnreachable | std::io::ErrorKind::NetworkUnreachable => {
                    Reason::NoRoute
                }
                // The tunnel says so when its SSH host key or login fails.
                std::io::ErrorKind::PermissionDenied => Reason::Other,
                _ => Reason::VncNoReply,
            },
            Error::Timeout => Reason::VncNoReply,
            Error::PasswordRequired | Error::UsernameRequired => Reason::PasswordMissing,
            Error::AuthFailed(_) => Reason::PasswordRefused,
            Error::UntrustedServerKey(_)
            | Error::CertificateRejected(_)
            | Error::RsaAesWithdrawn(_)
            | Error::EncryptionWithdrawn(_) => Reason::HostKey,
            _ => Reason::Other,
        }
    }

    pub fn of_ssh(error: &trinect_ssh::Error) -> Self {
        use trinect_ssh::Error;
        match error {
            Error::AuthFailed { .. } | Error::KeyNeedsPassphrase | Error::Key(_) => Reason::SshLogin,
            Error::HostKeyChanged { .. } | Error::HostKeyRejected(_) | Error::HostCertificate => {
                Reason::HostKey
            }
            Error::Timeout(_) => Reason::NoRoute,
            Error::Io(error) => match error.kind() {
                std::io::ErrorKind::HostUnreachable
                | std::io::ErrorKind::NetworkUnreachable
                | std::io::ErrorKind::TimedOut => Reason::NoRoute,
                _ => Reason::Other,
            },
            Error::Jump { source, .. } => Self::of_ssh(source),
            _ => Reason::Other,
        }
    }

    /// The cell text, in the user's language.
    pub fn text(self) -> String {
        match self {
            Reason::VncNoReply => t!("wall-reason-vnc-no-reply"),
            Reason::Closed => t!("wall-reason-closed"),
            Reason::PasswordMissing => t!("wall-reason-password-missing"),
            Reason::PasswordRefused => t!("wall-reason-password-refused"),
            Reason::GroupPasswordRefused => t!("wall-reason-group-password-refused"),
            Reason::SshLogin => t!("wall-reason-ssh-login"),
            Reason::HostKey => t!("wall-reason-host-key"),
            Reason::NoRoute => t!("wall-reason-no-route"),
            Reason::Other => t!("wall-reason-other"),
        }
    }

    /// Trying again later may work without anyone changing anything.
    pub fn may_pass(self) -> bool {
        matches!(self, Reason::VncNoReply | Reason::Closed | Reason::NoRoute)
    }
}

/// A connection that failed: its kind and the full message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failed {
    pub reason: Reason,
    pub message: String,
}

impl Failed {
    pub fn new(reason: Reason, message: impl Into<String>) -> Self {
        Self { reason, message: message.into() }
    }
}

impl std::fmt::Display for Failed {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

/// The Fluent selector of `failure-guidance` for a library message.
pub fn cause(reason: &str) -> &'static str {
    let reason = reason.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| reason.contains(word));
    // `vnc-proprietary-security` names RealVNC in every language and also
    // says "password". A refused login also says "refused": the login is
    // looked for first.
    if has(&["realvnc"]) {
        "vendor"
    } else if has(&["timed", "timeout", "esgotado"]) {
        "timeout"
    } else if has(&["auth", "autentica", "password", "senha", "denied", "key"]) {
        "auth"
    } else if has(&["refused", "recusad"]) {
        "refused"
    } else if has(&["resolve", "lookup", "nodename", "dns"]) {
        "address"
    } else {
        "other"
    }
}

/// The state word of a session tab, as the Fluent selector of
/// `status-session`. `vnc` is `(gave_up, reconnecting)` when the session
/// shows a screen; an SSH-only session is lost when its connection closed.
pub fn session_state(failed: bool, vnc: Option<(bool, bool)>, ssh_closed: bool) -> &'static str {
    match (failed, vnc) {
        (true, _) => "failed",
        (false, Some((true, _))) => "lost",
        (false, Some((false, true))) => "reconnecting",
        (false, Some(_)) => "connected",
        (false, None) if ssh_closed => "lost",
        (false, None) => "connected",
    }
}

fn clock() -> String {
    chrono::Local::now().format("%H:%M:%S").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cause_reads_the_library_message() {
        assert_eq!(cause("ssh: connect to 192.0.2.1 port 22: Connection timed out"), "timeout");
        assert_eq!(cause("Connection refused (os error 111)"), "refused");
        assert_eq!(cause("authentication failed: publickey"), "auth");
        let refused_login = "SSH ops: autenticação recusada para ops; tentado: senha recusada";
        assert_eq!(cause(refused_login), "auth");
        assert_eq!(cause("authentication refused for root"), "auth");
        assert_eq!(cause("failed to lookup address information"), "address");
        assert_eq!(cause("protocol error"), "other");
    }

    #[test]
    fn vnc_errors_name_their_reason() {
        use trinect_rfb::Error;
        let io = |kind| Error::Io(std::io::Error::from(kind));
        assert_eq!(Reason::of_vnc(&Error::Timeout), Reason::VncNoReply);
        assert_eq!(Reason::of_vnc(&io(std::io::ErrorKind::ConnectionRefused)), Reason::VncNoReply);
        assert_eq!(Reason::of_vnc(&io(std::io::ErrorKind::UnexpectedEof)), Reason::VncNoReply);
        assert_eq!(Reason::of_vnc(&io(std::io::ErrorKind::HostUnreachable)), Reason::NoRoute);
        assert_eq!(Reason::of_vnc(&io(std::io::ErrorKind::NetworkUnreachable)), Reason::NoRoute);
        assert_eq!(Reason::of_vnc(&Error::PasswordRequired), Reason::PasswordMissing);
        assert_eq!(Reason::of_vnc(&Error::UsernameRequired), Reason::PasswordMissing);
        assert_eq!(
            Reason::of_vnc(&Error::AuthFailed("authentication failed".into())),
            Reason::PasswordRefused
        );
        let key = trinect_rfb::ServerKey { modulus: vec![1], exponent: vec![1] };
        assert_eq!(Reason::of_vnc(&Error::UntrustedServerKey(key)), Reason::HostKey);
        assert_eq!(Reason::of_vnc(&Error::RsaAesWithdrawn(vec![2])), Reason::HostKey);
        assert_eq!(Reason::of_vnc(&Error::Protocol("x".into())), Reason::Other);
    }

    #[test]
    fn ssh_errors_name_their_reason() {
        use trinect_ssh::Error;
        let refused =
            Error::AuthFailed { user: "root".into(), tried: vec![trinect_ssh::Attempt::PasswordRefused] };
        assert_eq!(Reason::of_ssh(&refused), Reason::SshLogin);
        assert_eq!(Reason::of_ssh(&Error::KeyNeedsPassphrase), Reason::SshLogin);
        assert_eq!(Reason::of_ssh(&Error::HostKeyRejected("192.0.2.1".into())), Reason::HostKey);
        let changed = Error::HostKeyChanged {
            host: "192.0.2.1".into(),
            algorithm: "ssh-ed25519".into(),
            offered: "SHA256:a".into(),
            recorded: vec!["SHA256:b".into()],
        };
        assert_eq!(Reason::of_ssh(&changed), Reason::HostKey);
        assert_eq!(Reason::of_ssh(&Error::Timeout("192.0.2.1:22".into())), Reason::NoRoute);
        let unreachable = Error::Io(std::io::Error::from(std::io::ErrorKind::HostUnreachable));
        assert_eq!(Reason::of_ssh(&unreachable), Reason::NoRoute);
        let via = Error::Jump { via: "192.0.2.2".into(), source: Box::new(refused) };
        assert_eq!(Reason::of_ssh(&via), Reason::SshLogin);
        assert_eq!(Reason::of_ssh(&Error::Refused("canal".into())), Reason::Other);
    }

    #[test]
    fn only_a_failure_that_may_pass_is_tried_again() {
        assert!(Reason::VncNoReply.may_pass() && Reason::Closed.may_pass() && Reason::NoRoute.may_pass());
        for reason in [
            Reason::PasswordMissing,
            Reason::PasswordRefused,
            Reason::GroupPasswordRefused,
            Reason::SshLogin,
            Reason::HostKey,
            Reason::Other,
        ] {
            assert!(!reason.may_pass(), "{reason:?}");
        }
    }

    #[test]
    fn a_realvnc_only_server_is_named_with_its_types() {
        let error = trinect_rfb::Error::NoSupportedSecurity(vec![13, 128]);
        let text = vnc_error(&error);
        assert!(
            text.contains("RealVNC") && text.contains("13, 128") && text.contains("VNC password"),
            "{text}"
        );
        assert_eq!(cause(&text), "vendor");
        let other = trinect_rfb::Error::NoSupportedSecurity(vec![16]);
        assert_ne!(vnc_error(&other), other.to_string());
    }

    /// Every variant used to fall back to the library's English text, the
    /// greeting of a non-VNC service included.
    #[test]
    fn every_vnc_error_is_translated() {
        use trinect_rfb::Error;
        let io = |kind| Error::Io(std::io::Error::from(kind));
        let errors = [
            io(std::io::ErrorKind::ConnectionRefused),
            io(std::io::ErrorKind::UnexpectedEof),
            io(std::io::ErrorKind::Other),
            Error::NotRfb(b"SSH-2.0-Open".to_vec()),
            Error::Refused("too many".into()),
            Error::NoSupportedSecurity(vec![16]),
            Error::PasswordRequired,
            Error::UsernameRequired,
            Error::AuthFailed(String::new()),
            Error::AuthFailed("bad login".into()),
            Error::CredentialTooLong,
            Error::Tls("x".into()),
            Error::CaRequired,
            Error::InvalidCa("x".into()),
            Error::CertificateRejected("x".into()),
            Error::PlainWithoutCa,
            Error::AnonymousTls("TLSVnc".into()),
            Error::Timeout,
            Error::Protocol("x".into()),
            Error::RsaAesWithdrawn(vec![2]),
            Error::EncryptionWithdrawn(vec![2]),
            Error::MsLogonWithoutPrivateLink,
        ];
        for error in errors {
            let text = vnc_error(&error);
            assert_ne!(text, error.to_string());
            assert!(!text.contains("[83,"), "{text}");
        }
        let greeting = vnc_error(&Error::NotRfb(b"SSH-2.0-Open".to_vec()));
        assert!(
            greeting.contains("SSH-2.0-Open") && greeting.contains("não é um servidor VNC"),
            "{greeting}"
        );
        assert!(vnc_error(&Error::CaRequired).contains("Editar > VNC"));
    }

    /// The SSH library words its errors in English; the window shows them
    /// in the language of the interface, Portuguese in the tests.
    #[test]
    fn every_ssh_error_is_translated() {
        use trinect_ssh::{Attempt, Error};
        let tried = vec![
            Attempt::AgentNotSet,
            Attempt::AgentUnavailable("x".into()),
            Attempt::KeyUnreadable { path: "id_ed25519".into(), reason: "x".into() },
            Attempt::KeyRefused("id_ed25519".into()),
            Attempt::PasswordRefused,
            Attempt::KeyboardInteractiveRefused,
            Attempt::AgentKeysRefused,
            Attempt::EndedByServer,
            Attempt::NoCredentials,
        ];
        let errors = [
            Error::KeyNeedsPassphrase,
            Error::Timeout("192.0.2.1:22".into()),
            Error::HostKeyChanged {
                host: "192.0.2.1".into(),
                algorithm: "ssh-ed25519".into(),
                offered: "SHA256:a".into(),
                recorded: vec!["SHA256:b".into()],
            },
            Error::HostKeyRejected("192.0.2.1".into()),
            Error::HostCertificate,
            Error::NoKnownHostsPath,
            Error::Refused("exec".into()),
            Error::Jump { via: "192.0.2.9:22".into(), source: Box::new(Error::HostCertificate) },
            Error::PortInUse(8080),
            Error::AuthFailed { user: "ops".into(), tried: tried.clone() },
        ];
        for error in errors {
            assert_ne!(ssh_error(&error), error.to_string());
        }
        let refused = ssh_error(&Error::AuthFailed { user: "ops".into(), tried });
        for part in ["autenticação recusada para ops", "SSH_AUTH_SOCK não definido", "senha recusada"] {
            assert!(refused.contains(part), "{refused}");
        }
        assert_eq!(refused.matches("; ").count(), 9, "{refused}");
    }

    #[test]
    fn a_failed_tab_wins_over_the_connection_state() {
        assert_eq!(session_state(true, Some((false, false)), false), "failed");
        assert_eq!(session_state(true, None, false), "failed");
    }

    #[test]
    fn a_vnc_session_follows_its_reconnect_loop() {
        assert_eq!(session_state(false, Some((false, false)), true), "connected");
        assert_eq!(session_state(false, Some((false, true)), false), "reconnecting");
        assert_eq!(session_state(false, Some((true, true)), false), "lost");
    }

    #[test]
    fn an_ssh_only_session_is_lost_when_its_connection_closed() {
        assert_eq!(session_state(false, None, false), "connected");
        assert_eq!(session_state(false, None, true), "lost");
    }
}
