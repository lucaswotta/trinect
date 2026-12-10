//! What a session opens: built from a catalog connection and its vault
//! secrets, or from the quick connection form.

use crate::catalog::{Connection, Services};
use crate::prefs::{HostKeys, Preferences};
use crate::vault::Secret;

/// The host a connection is reached through: a catalog connection with SSH
/// or a typed `user@host:port`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Jump {
    pub label: String,
    /// The catalog connection, whose saved secrets log in to the jump.
    pub id: Option<String>,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub key_file: Option<std::path::PathBuf>,
    /// The group vaults the catalog jump inherits from.
    pub inherited_vaults: Vec<String>,
    /// "Chave de host nova" of the groups of the catalog jump.
    pub host_keys: Option<HostKeys>,
}

impl Jump {
    /// `None` for a direct connection, an unknown id or an unreadable address.
    pub fn resolve(spec: &str, catalog: &[Connection]) -> Option<Self> {
        let spec = spec.trim();
        if spec.is_empty() {
            return None;
        }
        if let Some(via) = catalog.iter().find(|c| c.id == spec) {
            return Some(Self {
                // The mockup names a catalog jump by its host (`promptHost`).
                label: via.host.clone(),
                id: Some(via.id.clone()),
                host: via.host.clone(),
                port: via.ssh.port,
                user: via.ssh.user.clone(),
                key_file: via.ssh.key_file.clone(),
                inherited_vaults: via.inherited_vaults.clone(),
                host_keys: via.group_host_keys,
            });
        }
        let (user, address) = spec.rsplit_once('@').map_or(("", spec), |(user, rest)| (user, rest));
        let (host, port) = match address.rsplit_once(':') {
            Some((host, port)) => (host, port.parse().ok()?),
            None => (address, crate::catalog::DEFAULT_SSH_PORT),
        };
        (!host.is_empty() && port > 0).then(|| Self {
            label: spec.to_string(),
            id: None,
            host: host.to_string(),
            port,
            user: user.to_string(),
            key_file: None,
            inherited_vaults: Vec::new(),
            host_keys: None,
        })
    }

    /// The login to the jump; reads the vault for a catalog jump, so call it
    /// off the UI thread.
    pub fn config(&self, prefs: &Preferences) -> Result<trinect_ssh::Config, String> {
        let secrets =
            self.id.as_deref().map(|id| Secrets::load(id, &self.inherited_vaults).0).unwrap_or_default();
        let base = trinect_ssh::Config::new(&self.host, &self.user).map_err(|error| error.to_string())?;
        let mut config = trinect_ssh::Config {
            port: self.port,
            password: secrets.ssh_password,
            key_file: self.key_file.as_deref().map(|key| prefs.resolve_key(key)),
            key_passphrase: secrets.ssh_key_passphrase,
            accept_new_host_keys: HostKeys::accept_new(prefs.host_keys, self.host_keys),
            ..base
        };
        if let Some(path) = prefs.known_hosts_path() {
            config.known_hosts = path;
        }
        Ok(config)
    }
}

pub struct Target {
    pub name: String,
    pub host: String,
    pub services: Services,
    pub vnc_port: u16,
    pub vnc_user: Option<String>,
    pub vnc_password: Option<String>,
    /// CA for the VeNCrypt X509 subtypes.
    pub vnc_ca: Option<std::path::PathBuf>,
    /// The SSH login, when SFTP, the terminal or the tunnel need it.
    pub ssh: Option<trinect_ssh::Config>,
    pub tunnel: bool,
    /// The jump the SSH login goes through, for the session header.
    pub jump: Option<Jump>,
    pub forwards: Vec<crate::catalog::Forward>,
}

/// The saved secrets of one connection.
#[derive(Default)]
pub struct Secrets {
    pub vnc_password: Option<String>,
    /// The VNC password is the one of a group credential.
    pub vnc_from_group: bool,
    pub ssh_password: Option<String>,
    pub ssh_key_passphrase: Option<String>,
}

impl Secrets {
    /// Reads them from the vault; a vault that cannot be reached gives no
    /// secrets and the reason, so the connection is still tried.
    /// `inherited_vaults` are the group vaults of `Connection::inherited_vaults`.
    pub fn load(connection_id: &str, inherited_vaults: &[String]) -> (Self, Option<String>) {
        let mut error = None;
        let secrets = Self::resolve(connection_id, inherited_vaults, |vault, secret| {
            crate::vault::get(vault, secret).unwrap_or_else(|reason| {
                error.get_or_insert(reason);
                None
            })
        });
        (secrets, error)
    }

    /// The first vault that has each secret. The inherited SSH login comes
    /// from the group, so the group's password goes before a copy the
    /// connection may keep, unless the login prompt saved one for this
    /// connection alone; a VNC password of the connection overrides the
    /// group's.
    fn resolve(
        connection_id: &str,
        inherited_vaults: &[String],
        mut get: impl FnMut(&str, Secret) -> Option<String>,
    ) -> Self {
        let own_first: Vec<&str> =
            std::iter::once(connection_id).chain(inherited_vaults.iter().map(String::as_str)).collect();
        let groups_first: Vec<&str> =
            inherited_vaults.iter().map(String::as_str).chain(std::iter::once(connection_id)).collect();
        let mut first = |vaults: &[&str], secret| {
            vaults
                .iter()
                .enumerate()
                .find_map(|(index, vault)| get(vault, secret).map(|found| (index, found)))
        };
        let vnc = first(&own_first, Secret::VncPassword);
        let mut first = |vaults: &[&str], secret| first(vaults, secret).map(|(_, found)| found);
        let own_ssh = match inherited_vaults.is_empty() {
            true => None,
            false => first(&[connection_id], Secret::SshOwnPassword),
        };
        Self {
            vnc_from_group: vnc.as_ref().is_some_and(|(index, _)| *index > 0),
            vnc_password: vnc.map(|(_, found)| found),
            ssh_password: own_ssh.or_else(|| first(&groups_first, Secret::SshPassword)),
            ssh_key_passphrase: first(&[connection_id], Secret::SshKeyPassphrase),
        }
    }
}

impl Target {
    pub fn from_connection(
        connection: &Connection,
        prefs: &Preferences,
        secrets: Secrets,
        jump: Option<Jump>,
    ) -> Result<Self, String> {
        let needs_ssh = connection.services.uses_ssh_login();
        let ssh = if needs_ssh {
            let base = trinect_ssh::Config::new(&connection.host, &connection.ssh.user)
                .map_err(|error| error.to_string())?;
            Some(trinect_ssh::Config {
                port: connection.ssh.port,
                password: secrets.ssh_password,
                key_file: connection.ssh.key_file.as_deref().map(|key| prefs.resolve_key(key)),
                key_passphrase: secrets.ssh_key_passphrase,
                jump: match &jump {
                    Some(jump) => Some(Box::new(jump.config(prefs)?)),
                    None => None,
                },
                ..base
            })
        } else {
            None
        };
        let mut target = Self {
            name: connection.name.clone(),
            host: connection.host.clone(),
            services: connection.services,
            vnc_port: connection.vnc.port,
            vnc_user: Some(connection.vnc.user.trim().to_string()).filter(|user| !user.is_empty()),
            vnc_password: secrets.vnc_password,
            vnc_ca: Some(connection.vnc.ca_file.trim()).filter(|path| !path.is_empty()).map(Into::into),
            ssh,
            tunnel: connection.tunnels_vnc(),
            jump: if needs_ssh { jump } else { None },
            forwards: if needs_ssh { connection.forwards() } else { Vec::new() },
        };
        target.apply(prefs);
        if let Some(ssh) = &mut target.ssh {
            ssh.accept_new_host_keys = HostKeys::accept_new(prefs.host_keys, connection.group_host_keys);
        }
        Ok(target)
    }

    /// Settings that come from the preferences, not from the connection.
    pub fn apply(&mut self, prefs: &Preferences) {
        let Some(ssh) = &mut self.ssh else { return };
        if let Some(path) = prefs.known_hosts_path() {
            ssh.known_hosts = path;
        }
        ssh.accept_new_host_keys = prefs.host_keys == HostKeys::AcceptNew;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::SshSettings;

    #[test]
    fn connection_becomes_a_target() {
        let connection = Connection {
            name: "Estação 301".into(),
            host: "192.0.2.10".into(),
            services: Services { sftp: false, vnc: true, ssh: true },
            ssh: SshSettings {
                user: "root".into(),
                port: 2222,
                key_file: Some("id_ed25519".into()),
                ..SshSettings::default()
            },
            ..Connection::new()
        };
        let prefs = Preferences {
            known_hosts: Some("/tmp/kh".into()),
            ssh_keys_dir: Some("/chaves".into()),
            ..Preferences::default()
        };
        let secrets = Secrets { vnc_password: Some("v".into()), ..Secrets::default() };
        let target = Target::from_connection(&connection, &prefs, secrets, None).unwrap();
        assert!(target.tunnel);
        assert_eq!(target.vnc_password.as_deref(), Some("v"));
        let ssh = target.ssh.unwrap();
        assert_eq!((ssh.port, ssh.user.as_str()), (2222, "root"));
        assert_eq!(ssh.known_hosts, std::path::Path::new("/tmp/kh"));
        assert_eq!(ssh.key_file.unwrap(), std::path::Path::new("/chaves/id_ed25519"));

        let vnc_only = Connection { services: Services::default(), ..connection };
        let target = Target::from_connection(&vnc_only, &prefs, Secrets::default(), None).unwrap();
        assert!(!target.tunnel && target.ssh.is_none());
        assert_eq!(target.vnc_ca, None);
    }

    #[test]
    fn the_group_choice_on_new_host_keys_goes_over_the_preference() {
        let mut connection = Connection {
            host: "192.0.2.10".into(),
            services: Services { sftp: true, vnc: false, ssh: true },
            ..Connection::new()
        };
        let accepts = |connection: &Connection, host_keys| {
            let prefs = Preferences { host_keys, ..Preferences::default() };
            let target = Target::from_connection(connection, &prefs, Secrets::default(), None).unwrap();
            target.ssh.unwrap().accept_new_host_keys
        };
        assert!(!accepts(&connection, HostKeys::Ask));
        assert!(accepts(&connection, HostKeys::AcceptNew));
        connection.group_host_keys = Some(HostKeys::Ask);
        assert!(!accepts(&connection, HostKeys::AcceptNew));
        connection.group_host_keys = Some(HostKeys::AcceptNew);
        assert!(accepts(&connection, HostKeys::Ask));

        let jump = Jump::resolve("ops@bastion", &[]).unwrap();
        let prefs = Preferences { host_keys: HostKeys::AcceptNew, ..Preferences::default() };
        assert!(jump.config(&prefs).unwrap().accept_new_host_keys);
    }

    /// The CA field of the editor reaches the VeNCrypt X509 configuration;
    /// before it there was nowhere to set it.
    #[test]
    fn vnc_ca_file_reaches_the_target() {
        let mut connection = Connection { host: "192.0.2.10".into(), ..Connection::new() };
        connection.vnc.ca_file = " /etc/vnc/ca.pem ".into();
        let target =
            Target::from_connection(&connection, &Preferences::default(), Secrets::default(), None).unwrap();
        assert_eq!(target.vnc_ca.as_deref(), Some(std::path::Path::new("/etc/vnc/ca.pem")));
    }

    #[test]
    fn group_passwords_fill_what_the_connection_lacks() {
        let vault = [
            ("c1", Secret::SshPassword, "copia-antiga"),
            ("c1", Secret::SshKeyPassphrase, "frase"),
            ("c2", Secret::VncPassword, "propria"),
            ("group-estacoes", Secret::VncPassword, "vnc-estacoes"),
            ("group-filiais", Secret::VncPassword, "vnc-filiais"),
            ("group-filiais", Secret::SshPassword, "ssh-filiais"),
            ("group-filiais", Secret::SshKeyPassphrase, "nao-herda"),
        ];
        let get = |id: &str, secret| {
            vault
                .iter()
                .find(|(at, kind, _)| *at == id && *kind == secret)
                .map(|(.., password)| password.to_string())
        };
        let groups = ["group-estacoes".to_string(), "group-filiais".to_string()];
        let secrets = Secrets::resolve("c1", &groups, get);
        assert_eq!(secrets.vnc_password.as_deref(), Some("vnc-estacoes"), "the nearest group");
        assert!(secrets.vnc_from_group);
        assert_eq!(secrets.ssh_password.as_deref(), Some("ssh-filiais"), "the group login over an old copy");
        assert_eq!(secrets.ssh_key_passphrase.as_deref(), Some("frase"));
        let secrets = Secrets::resolve("c2", &groups, get);
        assert_eq!(secrets.vnc_password.as_deref(), Some("propria"), "its own VNC password wins");
        assert!(!secrets.vnc_from_group);
        assert_eq!(secrets.ssh_key_passphrase, None, "the passphrase is never inherited");
        let secrets = Secrets::resolve("c1", &[], get);
        assert_eq!((secrets.vnc_password, secrets.ssh_password.as_deref()), (None, Some("copia-antiga")));
    }

    #[test]
    fn a_password_saved_at_the_login_prompt_beats_the_group() {
        let vault = [
            ("c1", Secret::SshPassword, "copia-antiga"),
            ("c1", Secret::SshOwnPassword, "digitada"),
            ("group-filiais", Secret::SshPassword, "ssh-filiais"),
        ];
        let get = |id: &str, secret| {
            vault
                .iter()
                .find(|(at, kind, _)| *at == id && *kind == secret)
                .map(|(.., password)| password.to_string())
        };
        let groups = ["group-filiais".to_string()];
        let secrets = Secrets::resolve("c1", &groups, get);
        assert_eq!(secrets.ssh_password.as_deref(), Some("digitada"));
        // A connection with its own login again uses the password of its
        // editor.
        let secrets = Secrets::resolve("c1", &[], get);
        assert_eq!(secrets.ssh_password.as_deref(), Some("copia-antiga"));
    }

    #[test]
    fn jump_from_the_catalog_or_typed() {
        let via = Connection {
            id: "b1".into(),
            name: "Bastião".into(),
            host: "192.0.2.1".into(),
            ssh: SshSettings { port: 2200, user: "ops".into(), ..SshSettings::default() },
            ..Connection::new()
        };
        let jump = Jump::resolve("b1", std::slice::from_ref(&via)).unwrap();
        assert_eq!(
            (jump.label.as_str(), jump.host.as_str(), jump.port, jump.id.as_deref()),
            ("192.0.2.1", "192.0.2.1", 2200, Some("b1"))
        );
        let typed = Jump::resolve("root@salto.lan:2222", &[]).unwrap();
        assert_eq!(
            (typed.user.as_str(), typed.host.as_str(), typed.port, typed.id),
            ("root", "salto.lan", 2222, None)
        );
        assert_eq!(Jump::resolve("salto.lan", &[]).unwrap().port, 22);
        assert!(Jump::resolve("", &[]).is_none() && Jump::resolve("x:porta", &[]).is_none());
    }
}
