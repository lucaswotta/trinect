//! "Publicar para a equipe": a group of the personal catalog written as a
//! team file, its group passwords sealed under the team password, to a path
//! (local or of the network) or, over SFTP, to a machine of the catalog.
//! The group itself becomes the root of the file: its subgroups show right
//! under the team, and its credential holds for every machine of the team.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::catalog::{self, Catalog, Connection, FOLDER_SEPARATOR, SavedCommand};
use crate::i18n::t;
use crate::prefs::Preferences;
use crate::target::{Jump, Secrets, Target};
use crate::vault::{self, Change, Secret};

/// Where a group is published and what goes with it, kept by group in the
/// catalog so the next publish is one click.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Publish {
    /// Path of the file, or the folder and file on the machine `connection`.
    #[serde(default)]
    pub path: String,
    /// Id of the catalog connection that receives the file over SFTP;
    /// empty for a path of this computer or of the network.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub connection: String,
    /// Names of the saved commands that go with the group.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<String>,
}

/// `path` of `group` as the team file names it: the group is the root.
fn inside<'a>(group: &str, path: &'a str) -> Option<&'a str> {
    if path == group {
        return Some("");
    }
    path.strip_prefix(group).and_then(|rest| rest.strip_prefix(FOLDER_SEPARATOR))
}

/// The saved commands offered with `group`: those for every connection and
/// those of the group and its subgroups.
pub fn offered_commands(catalog: &Catalog, group: &str) -> Vec<String> {
    catalog
        .commands
        .iter()
        .filter(|command| command.scope.is_empty() || inside(group, &command.scope).is_some())
        .map(|command| command.name.clone())
        .collect()
}

/// The settings of `group` and its subgroups, keyed by their path inside it.
fn keyed<T: Clone>(group: &str, map: &BTreeMap<String, T>) -> BTreeMap<String, T> {
    map.iter().filter_map(|(path, value)| Some((inside(group, path)?.to_string(), value.clone()))).collect()
}

/// The team file of `group`, its paths inside the group. Favorites, last
/// uses and "Só ver" are of each person and stay out; a command kept for a
/// group outside it goes as one for every machine of the team.
pub fn team_catalog(catalog: &Catalog, group: &str, commands: &[String]) -> Catalog {
    let mut part = Catalog {
        folders: catalog
            .folders
            .iter()
            .filter_map(|folder| inside(group, folder))
            .filter(|folder| !folder.is_empty())
            .map(str::to_string)
            .collect(),
        folder_colors: keyed(group, &catalog.folder_colors),
        folder_credentials: keyed(group, &catalog.folder_credentials),
        folder_sftp: keyed(group, &catalog.folder_sftp),
        connections: catalog
            .connections
            .iter()
            .filter_map(|connection| {
                let folder = inside(group, &connection.folder)?.to_string();
                Some(Connection { folder, ..crate::team::shared(connection) })
            })
            .collect(),
        commands: catalog
            .commands
            .iter()
            .filter(|command| commands.contains(&command.name))
            .map(|command| SavedCommand {
                scope: inside(group, &command.scope).unwrap_or_default().to_string(),
                ..command.clone()
            })
            .collect(),
        ..Catalog::default()
    };
    part.normalize();
    part
}

/// The group passwords of `part` in the vault, by group as the team file
/// names it.
fn group_passwords(part: &Catalog) -> Result<BTreeMap<String, Vec<(Secret, String)>>, String> {
    let mut found = BTreeMap::new();
    for (group, credential) in &part.folder_credentials {
        if credential.id.is_empty() {
            continue;
        }
        let mut values = Vec::new();
        for secret in [Secret::SshPassword, Secret::VncPassword] {
            if let Some(value) = vault::get(&credential.vault_id(), secret)? {
                values.push((secret, value));
            }
        }
        if !values.is_empty() {
            found.insert(group.clone(), values);
        }
    }
    Ok(found)
}

/// The text of the team file: `part`, with `passwords` sealed under
/// `team_password`.
pub fn team_text(
    part: &Catalog,
    passwords: &BTreeMap<String, Vec<(Secret, String)>>,
    team_password: Option<&str>,
) -> Result<String, String> {
    let text = part.to_toml();
    if passwords.is_empty() {
        return Ok(text);
    }
    let password = team_password.ok_or_else(|| t!("publish-needs-password"))?;
    let mut table: toml::Table = toml::from_str(&text).map_err(|error| error.to_string())?;
    crate::team_seal::seal_file(&mut table, password, passwords)?;
    // `format` first, as `Catalog::to_toml` writes it.
    let format = table.remove("format");
    let body = toml::to_string_pretty(&table).map_err(|error| error.to_string())?;
    Ok(match format {
        Some(format) => format!("format = {format}\n\n{body}"),
        None => body,
    })
}

/// Vault id of the team password `group` is published with.
fn password_vault(group: &str) -> String {
    format!("publish-{group}")
}

/// Whether a team password is kept for `group`.
pub fn has_password(group: &str) -> Result<bool, String> {
    Ok(vault::get(&password_vault(group), Secret::TeamPassword)?.is_some())
}

/// What the publish takes from the app, read on the interface thread.
pub struct Job {
    pub group: String,
    pub publish: Publish,
    pub part: Catalog,
    /// The receiving connection, with its jump, for SFTP.
    pub machine: Option<(Connection, Option<Jump>)>,
    pub prefs: Preferences,
    /// Typed in the dialog; empty to use the one kept.
    pub typed: String,
}

/// Writes the team file; returns how many connections went. A typed team
/// password is kept for the next publish only once the file is written.
pub async fn run(job: Job, prompt: trinect_ssh::HostKeyPrompt) -> Result<usize, String> {
    let Job { group, publish, part, machine, prefs, typed } = job;
    let text = {
        let (part, group, typed) = (part.clone(), group.clone(), typed.clone());
        tokio::task::spawn_blocking(move || {
            let passwords = group_passwords(&part)?;
            let password = if typed.is_empty() {
                vault::get(&password_vault(&group), Secret::TeamPassword)?
            } else {
                Some(typed)
            };
            team_text(&part, &passwords, password.as_deref())
        })
        .await
        .map_err(|error| error.to_string())??
    };
    match machine {
        None => {
            // Never creates the folder: a share not mounted would get a
            // file of its own at the empty mount point.
            let path = catalog::expand_home(&publish.path);
            tokio::task::spawn_blocking(move || catalog::replace_file(&path, &text))
                .await
                .map_err(|error| error.to_string())??;
        }
        Some((connection, jump)) => {
            let config = tokio::task::spawn_blocking(move || {
                let (secrets, _) = Secrets::load(&connection.id, &connection.inherited_vaults);
                Target::from_connection(&connection, &prefs, secrets, jump)
            })
            .await
            .map_err(|error| error.to_string())??
            .ssh
            .ok_or_else(|| t!("multi-no-ssh-login"))?;
            let link = trinect_ssh::Connection::open(&config, prompt)
                .await
                .map_err(|error| crate::failure::ssh_error(&error))?;
            let written = async {
                let sftp = link.sftp().await?;
                sftp.write_file(&publish.path, text.as_bytes()).await
            }
            .await;
            link.close().await;
            written.map_err(|error| format!("{}: {}", publish.path, crate::failure::ssh_error(&error)))?;
        }
    }
    if !typed.is_empty() {
        let account = password_vault(&group);
        tokio::task::spawn_blocking(move || {
            vault::apply(&account, Secret::TeamPassword, &Change::Set(typed))
        })
        .await
        .map_err(|error| error.to_string())??;
    }
    Ok(part.connections.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::GroupCredential;

    fn connection(id: &str, folder: &str) -> Connection {
        Connection {
            id: id.into(),
            name: id.into(),
            host: format!("{id}.example"),
            folder: folder.into(),
            ..Connection::new()
        }
    }

    #[test]
    fn the_group_becomes_the_root_of_the_team_file() {
        let mut catalog = Catalog {
            connections: vec![
                Connection {
                    favorite: true,
                    last_used: Some(9),
                    inherit: true,
                    ..connection("pdv1", "Barcelos/Loja 201")
                },
                connection("solto", "Barcelos"),
                connection("fora", "Servidores"),
            ],
            commands: vec![
                SavedCommand { name: "Todas".into(), command: "uptime".into(), ..Default::default() },
                SavedCommand {
                    name: "Loja".into(),
                    command: "df".into(),
                    scope: "Barcelos/Loja 201".into(),
                    ..Default::default()
                },
                SavedCommand {
                    name: "Servidor".into(),
                    command: "w".into(),
                    scope: "Servidores".into(),
                    ..Default::default()
                },
            ],
            ..Catalog::default()
        };
        catalog.folder_colors.insert("Barcelos/Loja 201".into(), "#0f8b8d".into());
        catalog.view_only_folders.insert("Barcelos".into());
        catalog.normalize();
        catalog.set_group_credential(
            "Barcelos",
            Some(GroupCredential { user: "root".into(), ..Default::default() }),
        );
        assert_eq!(offered_commands(&catalog, "Barcelos"), ["Todas", "Loja"]);
        let part = team_catalog(&catalog, "Barcelos", &["Todas".into(), "Loja".into()]);
        assert_eq!(part.folders, ["Loja 201"]);
        assert_eq!(part.folder_colors["Loja 201"], "#0f8b8d");
        assert_eq!(part.folder_credentials[""].user, "root");
        assert!(part.view_only_folders.is_empty());
        let pdv = part.get("pdv1").unwrap();
        assert_eq!(
            (pdv.folder.as_str(), pdv.favorite, pdv.last_used, pdv.ssh.user.as_str()),
            ("Loja 201", false, None, "root")
        );
        assert_eq!(part.get("solto").unwrap().folder, "");
        assert!(part.get("fora").is_none());
        let scopes: Vec<_> = part.commands.iter().map(|c| (c.name.as_str(), c.scope.as_str())).collect();
        assert_eq!(scopes, [("Todas", ""), ("Loja", "Loja 201")]);
    }

    #[test]
    fn a_published_file_has_no_open_password_and_reads_back_as_the_team() {
        let mut catalog = Catalog {
            connections: vec![Connection { inherit: true, ..connection("pdv1", "Barcelos/Loja 201") }],
            ..Catalog::default()
        };
        catalog.normalize();
        catalog.set_group_credential(
            "Barcelos",
            Some(GroupCredential { id: "g".into(), user: "root".into(), ..Default::default() }),
        );
        let part = team_catalog(&catalog, "Barcelos", &[]);
        let passwords =
            BTreeMap::from([(String::new(), vec![(Secret::SshPassword, "s3cret-root".to_string())])]);
        assert_eq!(team_text(&part, &passwords, None).unwrap_err(), t!("publish-needs-password"));
        let text = team_text(&part, &passwords, Some("senha da equipe")).unwrap();
        assert!(text.starts_with("format = "), "{text}");
        assert!(!text.contains("s3cret"), "{text}");
        let read = Catalog::from_toml(&text).unwrap();
        assert_eq!(read.get("pdv1").unwrap().ssh.user, "root");
        let locked = crate::team_seal::Locked::read(&text).unwrap().unwrap();
        let opened = locked.open("senha da equipe").unwrap().unwrap();
        assert_eq!(opened, [("group-g".to_string(), Secret::SshPassword, "s3cret-root".to_string())]);
        assert_eq!(team_text(&part, &BTreeMap::new(), None).unwrap(), part.to_toml(), "nothing to seal");
    }
}
