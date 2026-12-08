//! Variables of the saved commands: `{data}`, `{host}`, `{nome}`, `{grupo}`
//! (and `{date}`, `{name}`, `{group}`) and one per `chave=valor` tag of the
//! connection, filled in when the command is sent.

use crate::catalog::Connection;

/// The values a command of one machine is filled with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Vars {
    pairs: Vec<(String, String)>,
    /// `YYYY-MM-DD`; the local date of the moment the command is sent when
    /// `None`.
    today: Option<String>,
}

impl Vars {
    /// `tags` give `{chave}` for each `chave=valor` or `chave:valor` among
    /// them.
    pub fn new(name: &str, host: &str, folder: &str, tags: &[String]) -> Self {
        let mut pairs: Vec<(String, String)> =
            [("host", host), ("nome", name), ("name", name), ("grupo", folder), ("group", folder)]
                .into_iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect();
        for tag in tags {
            if let Some((key, value)) = tag.split_once(['=', ':'])
                && is_name(key.trim())
            {
                pairs.push((key.trim().to_string(), value.trim().to_string()));
            }
        }
        Self { pairs, today: None }
    }

    pub fn of(connection: &Connection) -> Self {
        Self::new(&connection.name, &connection.host, &connection.folder, &connection.tags)
    }

    fn get(&self, key: &str) -> Option<String> {
        if key == "data" || key == "date" {
            let today = self.today.clone();
            return Some(today.unwrap_or_else(|| chrono::Local::now().format("%Y-%m-%d").to_string()));
        }
        self.pairs.iter().find(|(known, _)| known == key).map(|(_, value)| value.clone())
    }
}

fn is_name(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-')
}

/// `command` with each known `{variable}` replaced. Unknown names stay as
/// typed, and so does `${variable}`, which belongs to the shell, as `{print
/// $1}` of awk or a brace expansion do.
pub fn expand(command: &str, vars: &Vars) -> String {
    let mut out = String::with_capacity(command.len());
    let mut rest = command;
    while let Some(open) = rest.find('{') {
        let (before, after) = rest.split_at(open);
        out.push_str(before);
        let value = after[1..]
            .find('}')
            .map(|close| &after[1..=close])
            .filter(|key| !before.ends_with('$') && is_name(key))
            .and_then(|key| vars.get(key).map(|value| (key.len(), value)));
        match value {
            Some((length, value)) => {
                out.push_str(&value);
                rest = &after[length + 2..];
            }
            None => {
                out.push('{');
                rest = &after[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars() -> Vars {
        let tags = ["loja=232".to_string(), "região: sul".to_string(), "linux".to_string()];
        let vars = Vars::new("Caixa 3", "10.0.0.7", "Filiais/Filial 232", &tags);
        Vars { today: Some("2026-12-08".into()), ..vars }
    }

    #[test]
    fn the_date_is_the_local_one_of_the_moment_it_is_sent() {
        let date = expand("{data}", &Vars::default());
        assert_eq!(date, chrono::Local::now().format("%Y-%m-%d").to_string());
    }

    #[test]
    fn fills_the_known_variables_and_the_tags() {
        let vars = vars();
        assert_eq!(
            expand("tail /var/log/pdv-{data}.log # {nome} {host} {grupo}", &vars),
            "tail /var/log/pdv-2026-12-08.log # Caixa 3 10.0.0.7 Filiais/Filial 232"
        );
        assert_eq!(expand("echo {loja} {região} {date}", &vars), "echo 232 sul 2026-12-08");
    }

    #[test]
    fn leaves_what_belongs_to_the_shell() {
        let vars = vars();
        for command in ["awk '{print $1}'", "echo ${host}", "cp a{,.bak}", "echo {linux} {", "{}"] {
            assert_eq!(expand(command, &vars), command);
        }
        assert_eq!(expand("echo ${HOME} {host}", &vars), "echo ${HOME} 10.0.0.7");
    }
}
