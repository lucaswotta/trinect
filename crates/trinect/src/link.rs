//! `trinect://open` links, for any page or app that knows the machine:
//!
//! ```text
//! trinect://open?host=192.0.2.10&user=suporte&name=Caixa%2001&services=ssh,sftp,vnc
//! trinect://open?id=<id of a catalog connection>
//! ```
//!
//! A link names a machine and never carries a secret: one with a password,
//! key or token is refused, since it stays in the browser history and in
//! the page that made it.

use crate::catalog::{Connection, Services};
use crate::i18n::t;

const SCHEME: &str = "trinect:";
/// The flag the installers register before the link.
pub const FLAG: &str = "--open-link";
/// Parts of a parameter name that mean a secret.
const SECRET_NAMES: [&str; 6] = ["pass", "senha", "pwd", "secret", "token", "key"];

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Link {
    /// A catalog connection by id; `host` is then only a fallback.
    pub id: Option<String>,
    pub host: Option<String>,
    pub user: Option<String>,
    /// The SSH port, or the VNC port of a link with VNC alone.
    pub port: Option<u16>,
    pub name: Option<String>,
    pub services: Option<Services>,
}

pub fn is_link(arg: &str) -> bool {
    arg.get(..SCHEME.len()).is_some_and(|scheme| scheme.eq_ignore_ascii_case(SCHEME))
}

/// The link of a command line: `--open-link URL`, as the installers
/// register it, or the URL alone.
pub fn in_args(args: &[String]) -> Option<&str> {
    match args {
        [flag, url] if flag == FLAG => Some(url),
        [url] if is_link(url) => Some(url),
        _ => None,
    }
}

pub fn parse(url: &str) -> Result<Link, String> {
    if !is_link(url) {
        return Err(t!("link-invalid", link = url));
    }
    let rest = url[SCHEME.len()..].trim_start_matches('/');
    let (action, query) = rest.split_once('?').unwrap_or((rest, ""));
    // Browsers on Windows add a slash after the host part.
    if !action.trim_end_matches('/').eq_ignore_ascii_case("open") {
        return Err(t!("link-invalid", link = url));
    }
    let mut link = Link::default();
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        let name = decode(name).ok_or_else(|| t!("link-invalid", link = url))?.to_lowercase();
        if SECRET_NAMES.iter().any(|secret| name.contains(secret)) {
            return Err(t!("link-secret", param = name));
        }
        let value = decode(value).ok_or_else(|| t!("link-invalid", link = url))?;
        let value = value.trim();
        let text = || (!value.is_empty()).then(|| value.to_owned());
        match name.as_str() {
            "id" => link.id = text(),
            "host" => link.host = text(),
            "user" => link.user = text(),
            "name" => link.name = text(),
            "port" => {
                let port = value.parse().ok().filter(|&port| port > 0);
                link.port = Some(port.ok_or_else(|| t!("link-bad-port", port = value))?);
            }
            "services" => {
                link.services =
                    Some(services(value).ok_or_else(|| t!("link-bad-services", services = value))?)
            }
            // A parameter of a later version: the link still opens.
            _ => log::info!("link.ignored {name}"),
        }
    }
    if link.host.as_deref().is_some_and(|host| host.chars().any(|c| c.is_whitespace() || c.is_control())) {
        return Err(t!("link-invalid", link = url));
    }
    if link.id.is_none() && link.host.is_none() {
        return Err(t!("link-no-host"));
    }
    Ok(link)
}

impl Link {
    /// The catalog connection the link names: by id, else by host, the one
    /// with the link's user first. The link changes nothing in it.
    pub fn find<'a>(&self, connections: &'a [Connection]) -> Option<&'a Connection> {
        if let Some(id) = &self.id
            && let Some(found) = connections.iter().find(|connection| &connection.id == id)
        {
            return Some(found);
        }
        let host = self.host.as_deref()?;
        let same_host = || connections.iter().filter(|connection| connection.host.eq_ignore_ascii_case(host));
        let same_user =
            |connection: &&Connection| self.user.as_ref().is_some_and(|user| &connection.ssh.user == user);
        same_host().find(same_user).or_else(|| same_host().next())
    }
}

fn services(list: &str) -> Option<Services> {
    let mut services = Services { sftp: false, vnc: false, ssh: false };
    for service in list.split(',').map(str::trim).filter(|service| !service.is_empty()) {
        match service.to_ascii_lowercase().as_str() {
            "ssh" => services.ssh = true,
            "sftp" => services.sftp = true,
            "vnc" => services.vnc = true,
            _ => return None,
        }
    }
    (services.ssh || services.sftp || services.vnc).then_some(services)
}

/// Percent-decoding, with `+` as a space as forms send it.
fn decode(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.bytes();
    while let Some(byte) = rest.next() {
        bytes.push(match byte {
            b'+' => b' ',
            b'%' => {
                let digits = [rest.next()?, rest.next()?];
                u8::from_str_radix(std::str::from_utf8(&digits).ok()?, 16).ok()?
            }
            _ => byte,
        });
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_link_is_read_with_its_values_decoded() {
        let link = parse("trinect://open?host=10.29.3.200&user=suporte&port=2222&name=Loja%20207+Concentrador&services=ssh,sftp,vnc")
            .unwrap();
        assert_eq!(
            link,
            Link {
                id: None,
                host: Some("10.29.3.200".into()),
                user: Some("suporte".into()),
                port: Some(2222),
                name: Some("Loja 207 Concentrador".into()),
                services: Some(Services { sftp: true, vnc: true, ssh: true }),
            }
        );
        assert_eq!(parse("TRINECT://open/?id=abc").unwrap().id.as_deref(), Some("abc"));
        assert_eq!(
            parse("trinect:open?host=h&later=1").unwrap().host.as_deref(),
            Some("h"),
            "unknown parameters wait"
        );
    }

    #[test]
    fn a_link_without_a_machine_or_with_bad_values_is_refused() {
        assert!(parse("trinect://open").is_err());
        assert!(parse("trinect://open?user=suporte").is_err());
        assert!(parse("trinect://close?host=h").is_err());
        assert!(parse("https://open?host=h").is_err());
        assert!(parse("trinect://open?host=h&port=0").is_err());
        assert!(parse("trinect://open?host=h&port=70000").is_err());
        assert!(parse("trinect://open?host=h&services=rdp").is_err());
        assert!(parse("trinect://open?host=h&services=").is_err());
        assert!(parse("trinect://open?host=a%20b").is_err());
        assert!(parse("trinect://open?host=%zz").is_err());
        assert!(parse("trinect://open?host=%ff").is_err(), "not UTF-8");
    }

    #[test]
    fn a_link_with_a_secret_is_refused() {
        for secret in [
            "password=x",
            "pass=x",
            "senha=x",
            "pwd=x",
            "token=x",
            "ssh_key=x",
            "passphrase=x",
            "api%5Fkey=x",
        ] {
            let url = format!("trinect://open?host=h&{secret}");
            assert!(parse(&url).is_err(), "{url}");
        }
    }

    #[test]
    fn the_command_line_carries_the_link_with_or_without_the_flag() {
        let args = |list: &[&str]| list.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
        assert_eq!(in_args(&args(&["--open-link", "trinect://open?host=h"])), Some("trinect://open?host=h"));
        assert_eq!(in_args(&args(&["trinect://open?host=h"])), Some("trinect://open?host=h"));
        assert_eq!(in_args(&args(&["192.0.2.10"])), None);
        assert_eq!(in_args(&args(&["--ssh", "u", "h"])), None);
    }

    #[test]
    fn the_catalog_connection_is_found_by_id_then_host_and_user() {
        let connection = |id: &str, host: &str, user: &str| {
            let mut connection = Connection::new();
            connection.id = id.into();
            connection.host = host.into();
            connection.ssh.user = user.into();
            connection
        };
        let catalog = [
            connection("a", "10.0.0.1", "root"),
            connection("b", "10.0.0.1", "suporte"),
            connection("c", "pdv", ""),
        ];
        let found = |url: &str| parse(url).unwrap().find(&catalog).map(|connection| connection.id.clone());
        assert_eq!(found("trinect://open?id=c"), Some("c".into()));
        assert_eq!(found("trinect://open?id=gone&host=PDV"), Some("c".into()));
        assert_eq!(found("trinect://open?host=10.0.0.1&user=suporte"), Some("b".into()));
        assert_eq!(found("trinect://open?host=10.0.0.1"), Some("a".into()));
        assert_eq!(found("trinect://open?host=10.0.0.9"), None);
    }
}
