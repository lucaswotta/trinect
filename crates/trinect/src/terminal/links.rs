//! Finds web links, IP addresses and host names in a line of terminal text.

use std::net::Ipv4Addr;
use std::ops::Range;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// `http`, `https` or `ftp`, opened in the browser.
    Url(String),
    /// Offered as a quick connection.
    Host { user: Option<String>, host: String, port: Option<u16> },
}

impl Target {
    /// The address as the quick connection takes it.
    pub fn host_label(&self) -> Option<String> {
        let Target::Host { user, host, port } = self else { return None };
        let mut label = String::new();
        if let Some(user) = user {
            label.push_str(&format!("{user}@"));
        }
        label.push_str(host);
        if let Some(port) = port {
            label.push_str(&format!(":{port}"));
        }
        Some(label)
    }
}

/// A target and where it is in the line, in `char` positions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub chars: Range<usize>,
    pub target: Target,
}

const SCHEMES: [&str; 3] = ["https://", "http://", "ftp://"];

/// Endings that make a dotted word a host name rather than a file name or a
/// version number: the ones seen in company and home networks.
const TLDS: [&str; 10] = ["br", "com", "net", "org", "io", "dev", "local", "lan", "internal", "corp"];

pub fn find(line: &str) -> Vec<Found> {
    let chars: Vec<char> = line.chars().collect();
    let mut found = Vec::new();
    let mut start = 0;
    while start < chars.len() {
        if let Some(end) = url_end(&chars, start) {
            let url: String = chars[start..end].iter().collect();
            found.push(Found { chars: start..end, target: Target::Url(url) });
            start = end;
        } else if is_host_char(chars[start]) && (start == 0 || !is_host_char(chars[start - 1])) {
            let end = (start..chars.len()).find(|&i| !is_host_char(chars[i])).unwrap_or(chars.len());
            found.extend(host_in(&chars, start..end));
            start = end;
        } else {
            start += 1;
        }
    }
    found
}

/// The target of an OSC 8 hyperlink. The program sets its URI apart from
/// the text shown, so a `file:`, `ms-msdt:` or `search-ms:` link may read
/// as a web address; only the web schemes go to the browser.
pub fn hyperlink(uri: &str) -> Option<Target> {
    let lower = uri.to_ascii_lowercase();
    SCHEMES.iter().any(|scheme| lower.starts_with(scheme)).then(|| Target::Url(uri.to_string()))
}

fn url_end(chars: &[char], start: usize) -> Option<usize> {
    let rest: String = chars[start..chars.len().min(start + 8)].iter().collect();
    let scheme = SCHEMES.iter().find(|scheme| rest.to_ascii_lowercase().starts_with(*scheme))?;
    if start > 0 && chars[start - 1].is_alphanumeric() {
        return None;
    }
    let mut end = start + scheme.len();
    while end < chars.len() && !chars[end].is_whitespace() && !"\"'<>`|{}".contains(chars[end]) {
        end += 1;
    }
    // Punctuation after a link belongs to the sentence; a closing
    // parenthesis only when the link did not open one.
    loop {
        let last = chars[end - 1];
        let opened = chars[start..end].iter().filter(|&&c| c == '(').count();
        let closed = chars[start..end].iter().filter(|&&c| c == ')').count();
        if ".,:;!?".contains(last) || (last == ')' && closed > opened) {
            end -= 1;
        } else {
            break;
        }
    }
    (end > start + scheme.len()).then_some(end)
}

fn is_host_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || "._-@:/".contains(c)
}

/// The host in a word such as `root@web117`, `192.0.2.10:5900`,
/// `inet 192.0.2.10/24` or `addr:192.0.2.10`.
fn host_in(chars: &[char], word: Range<usize>) -> Option<Found> {
    let text: String = chars[word.clone()].iter().collect();
    // A CIDR suffix or path ends the address; a `label:` before it is not
    // part of it.
    let mut offset = 0;
    let mut candidate = text.as_str();
    if let Some(slash) = candidate.find('/') {
        candidate = &candidate[..slash];
    }
    loop {
        let trimmed = candidate.trim_end_matches(['.', ':', '-']);
        if let Some(target) = parse_host(trimmed) {
            let start = word.start + offset;
            return Some(Found { chars: start..start + trimmed.chars().count(), target });
        }
        let colon = candidate.find(':')?;
        offset += colon + 1;
        candidate = &candidate[colon + 1..];
    }
}

fn parse_host(text: &str) -> Option<Target> {
    let (user, rest) = match text.split_once('@') {
        Some((user, rest)) if is_user(user) => (Some(user.to_string()), rest),
        Some(_) => return None,
        None => (None, text),
    };
    let (host, port) = match rest.rsplit_once(':') {
        Some((host, port)) => (host, Some(port.parse::<u16>().ok().filter(|&port| port > 0)?)),
        None => (rest, None),
    };
    let named = |labels: &[&str]| {
        labels.iter().all(|label| {
            !label.is_empty()
                && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                && !label.starts_with('-')
                && !label.ends_with('-')
        })
    };
    let labels: Vec<&str> = host.split('.').collect();
    let valid = if host.parse::<Ipv4Addr>().is_ok() {
        true
    } else if labels.iter().all(|label| label.chars().all(|c| c.is_ascii_digit())) {
        // Dotted numbers that are not an address, such as a version.
        false
    } else if user.is_some() {
        named(&labels) && host.chars().any(|c| c.is_ascii_alphabetic())
    } else {
        let last = labels.last()?.to_ascii_lowercase();
        labels.len() >= 2 && named(&labels) && TLDS.contains(&last.as_str())
    };
    valid.then(|| Target::Host { user, host: host.to_string(), port })
}

fn is_user(user: &str) -> bool {
    !user.is_empty() && user.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(user: Option<&str>, host: &str, port: Option<u16>) -> Target {
        Target::Host { user: user.map(String::from), host: host.into(), port }
    }

    fn targets(line: &str) -> Vec<(String, Target)> {
        find(line)
            .into_iter()
            .map(|found| {
                let text: String = line.chars().skip(found.chars.start).take(found.chars.len()).collect();
                (text, found.target)
            })
            .collect()
    }

    #[test]
    fn urls_drop_trailing_punctuation() {
        assert_eq!(
            targets("veja https://example.com/a?b=1, e (http://x.lan/doc)."),
            vec![
                ("https://example.com/a?b=1".into(), Target::Url("https://example.com/a?b=1".into())),
                ("http://x.lan/doc".into(), Target::Url("http://x.lan/doc".into())),
            ]
        );
        assert_eq!(
            targets("https://pt.wikipedia.org/wiki/Rust_(linguagem)"),
            vec![(
                "https://pt.wikipedia.org/wiki/Rust_(linguagem)".into(),
                Target::Url("https://pt.wikipedia.org/wiki/Rust_(linguagem)".into())
            )]
        );
    }

    #[test]
    fn hyperlinks_open_only_web_schemes() {
        assert_eq!(hyperlink("HTTPS://intranet/a"), Some(Target::Url("HTTPS://intranet/a".into())));
        assert_eq!(hyperlink("ftp://x.lan/f"), Some(Target::Url("ftp://x.lan/f".into())));
        for uri in
            ["file:///C:/Windows/System32/calc.exe", "ms-msdt:/id", "search-ms:query=x", "vscode://x", ""]
        {
            assert_eq!(hyperlink(uri), None, "{uri}");
        }
    }

    #[test]
    fn addresses_in_command_output() {
        assert_eq!(
            targets("    inet 192.0.2.10/24 brd 192.0.2.255 scope global eth0"),
            vec![
                ("192.0.2.10".into(), host(None, "192.0.2.10", None)),
                ("192.0.2.255".into(), host(None, "192.0.2.255", None)),
            ]
        );
        assert_eq!(
            targets("inet addr:192.168.0.10  Bcast:192.168.0.255"),
            vec![
                ("192.168.0.10".into(), host(None, "192.168.0.10", None)),
                ("192.168.0.255".into(), host(None, "192.168.0.255", None)),
            ]
        );
        assert_eq!(
            targets("vnc 192.0.2.10:5900."),
            vec![("192.0.2.10:5900".into(), host(None, "192.0.2.10", Some(5900)))]
        );
    }

    #[test]
    fn user_at_host_and_named_hosts() {
        assert_eq!(
            targets("[root@web117 ~]#"),
            vec![("root@web117".into(), host(Some("root"), "web117", None))]
        );
        assert_eq!(
            targets("ssh suporte@filial117.example.com"),
            vec![(
                "suporte@filial117.example.com".into(),
                host(Some("suporte"), "filial117.example.com", None)
            )]
        );
        assert_eq!(targets("ping srv01.corp"), vec![("srv01.corp".into(), host(None, "srv01.corp", None))]);
    }

    #[test]
    fn file_names_and_versions_are_not_hosts() {
        assert!(targets("vim /etc/hosts.allow nota.txt libc.so.6 1.2.3 v0.26.0 a@b@c").is_empty());
        assert!(targets("999.1.1.1 10.0.0.1:99999 10.0.0").is_empty());
        assert!(targets("abchttps://x.com").is_empty());
    }
}
