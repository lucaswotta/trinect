//! "Publicar para a equipe": a group of the personal catalog written as a
//! team file, its group passwords sealed under the team password, to a path
//! (local or of the network) or, over SFTP, to a machine of the catalog.
//! The group itself becomes the root of the file: its subgroups show right
//! under the team, and its credential holds for every machine of the team.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::catalog::{self, Catalog, Connection, FOLDER_SEPARATOR, GroupCredential, SavedCommand};
use crate::i18n::t;
use crate::prefs::Preferences;
use crate::target::{Jump, Secrets, Target};
use crate::vault::{self, Change, Secret};

/// Where a group is published and what goes with it, kept by group in the
/// catalog so the next publish is one click.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Publish {
    /// Stable key of the team password kept for it, so renaming the group
    /// keeps it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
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
        .filter(|command| offered(group, command))
        .map(|command| command.name.clone())
        .collect()
}

/// Whether `command` goes with `group`: kept for every connection or for
/// the group or one of its subgroups.
fn offered(group: &str, command: &SavedCommand) -> bool {
    command.scope.is_empty() || inside(group, &command.scope).is_some()
}

/// The settings of `group` and its subgroups, keyed by their path inside it.
fn keyed<T: Clone>(group: &str, map: &BTreeMap<String, T>) -> BTreeMap<String, T> {
    map.iter().filter_map(|(path, value)| Some((inside(group, path)?.to_string(), value.clone()))).collect()
}

/// A key file by its full path is of this computer; a name alone is taken
/// from the SSH keys folder of each person.
fn of_this_computer(path: &std::path::Path) -> bool {
    path.is_absolute() || path.starts_with("~") || path.has_root()
}

/// A jump to a connection outside `group` goes as its address: the
/// connection does not travel with the team file.
fn team_jump(catalog: &Catalog, group: &str, jump: &str) -> String {
    match catalog.get(jump.trim()) {
        Some(via) if inside(group, &via.folder).is_none() => {
            let user = if via.ssh.user.is_empty() { String::new() } else { format!("{}@", via.ssh.user) };
            format!("{user}{}:{}", via.host, via.ssh.port)
        }
        _ => jump.to_string(),
    }
}

fn team_credential(catalog: &Catalog, group: &str, credential: &GroupCredential) -> GroupCredential {
    GroupCredential {
        key_file: credential.key_file.clone().filter(|path| !of_this_computer(path)),
        jump: team_jump(catalog, group, &credential.jump),
        ..credential.clone()
    }
}

/// The credential the machines of `group` follow from the groups above it,
/// as the root of the team file: the nearest one with a login, with the
/// forwards of all of them and the nearest "Chave de host nova".
fn inherited_root(catalog: &Catalog, group: &str) -> Option<GroupCredential> {
    let found: Vec<&GroupCredential> =
        catalog::group_credentials(&catalog.folder_credentials, group).into_iter().map(|(_, c)| c).collect();
    let nearest = found.iter().find(|credential| credential.has_login()).or(found.first())?;
    Some(GroupCredential {
        forwards: found.iter().flat_map(|credential| credential.forwards.iter().cloned()).collect(),
        host_keys: found.iter().find_map(|credential| credential.host_keys),
        ..(*nearest).clone()
    })
}

/// The connection as it goes in the team file of `group`: favorite, last
/// use and "Só ver" are of each person, and so are a key or CA file of
/// this computer.
fn team_connection(catalog: &Catalog, group: &str, connection: &Connection) -> Option<Connection> {
    let folder = inside(group, &connection.folder)?.to_string();
    let mut shared = Connection { folder, ..crate::team::shared(connection) };
    shared.ssh.key_file = shared.ssh.key_file.filter(|path| !of_this_computer(path));
    shared.ssh.jump = team_jump(catalog, group, &shared.ssh.jump);
    shared.vnc.ca_file.clear();
    shared.vnc.view_only = None;
    Some(shared)
}

/// The team file of `group`, its paths inside the group. What is of each
/// person or of this computer stays out (see `team_connection`); a group
/// without a credential of its own takes, as the root, the one its
/// machines follow from above it. A command goes only if kept for every
/// connection or for the group.
pub fn team_catalog(catalog: &Catalog, group: &str, commands: &[String]) -> Catalog {
    let mut credentials = keyed(group, &catalog.folder_credentials);
    if !credentials.contains_key("")
        && let Some(root) = inherited_root(catalog, group)
    {
        credentials.insert(String::new(), root);
    }
    let mut part = Catalog {
        folders: catalog
            .folders
            .iter()
            .filter_map(|folder| inside(group, folder))
            .filter(|folder| !folder.is_empty())
            .map(str::to_string)
            .collect(),
        folder_colors: keyed(group, &catalog.folder_colors),
        folder_credentials: credentials
            .iter()
            .map(|(path, credential)| (path.clone(), team_credential(catalog, group, credential)))
            .collect(),
        folder_sftp: keyed(group, &catalog.folder_sftp),
        connections: catalog
            .connections
            .iter()
            .filter_map(|connection| team_connection(catalog, group, connection))
            .collect(),
        commands: catalog
            .commands
            .iter()
            .filter(|command| offered(group, command) && commands.contains(&command.name))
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
/// names it. The SSH password of a credential that logs in with a key is
/// an old one left in the vault, and stays out.
pub fn group_passwords(part: &Catalog) -> Result<BTreeMap<String, Vec<(Secret, String)>>, String> {
    let mut found = BTreeMap::new();
    for (group, credential) in &part.folder_credentials {
        if credential.id.is_empty() {
            continue;
        }
        let mut values = Vec::new();
        let ssh = (credential.auth == catalog::CredentialAuth::Password).then_some(Secret::SshPassword);
        for secret in ssh.into_iter().chain([Secret::VncPassword]) {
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
/// `team_password` and the file signed with it. Without passwords to seal
/// and without a team password, the file goes as it is.
pub fn team_text(
    part: &Catalog,
    passwords: &BTreeMap<String, Vec<(Secret, String)>>,
    team_password: Option<&str>,
) -> Result<String, String> {
    let text = part.to_toml();
    let Some(password) = team_password else {
        return if passwords.is_empty() { Ok(text) } else { Err(t!("publish-needs-password")) };
    };
    let (seal, key) = crate::team_seal::TeamKey::create(password)?;
    let mut table: toml::Table = toml::from_str(&text).map_err(|error| error.to_string())?;
    crate::team_seal::seal_passwords(&mut table, &key, passwords)?;
    // `format` first, as `Catalog::to_toml` writes it.
    let format = table.remove("format");
    let body = toml::to_string_pretty(&table).map_err(|error| error.to_string())?;
    let body = match format {
        Some(format) => format!("format = {format}\n\n{body}"),
        None => body,
    };
    crate::team_seal::sign(&body, &seal, &key)
}

/// Vault id of the team password a group is published with.
fn password_vault(publish_id: &str) -> String {
    format!("publish-{publish_id}")
}

/// Whether a team password is kept for the publish `publish_id`.
pub fn has_password(publish_id: &str) -> Result<bool, String> {
    Ok(vault::get(&password_vault(publish_id), Secret::TeamPassword)?.is_some())
}

/// What the publish takes from the app, read on the interface thread.
pub struct Job {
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
    let Job { publish, part, machine, prefs, typed } = job;
    let text = {
        let (part, id, typed) = (part.clone(), publish.id.clone(), typed.clone());
        tokio::task::spawn_blocking(move || {
            let passwords = group_passwords(&part)?;
            let password = if typed.is_empty() {
                vault::get(&password_vault(&id), Secret::TeamPassword)?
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
        let account = password_vault(&publish.id);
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
        let locked = crate::team_seal::Locked::read(Some("n2"), &text).unwrap().unwrap();
        let opened = locked.open("senha da equipe").unwrap().unwrap();
        assert_eq!(opened.set, [("group-n2-g".to_string(), Secret::SshPassword, "s3cret-root".to_string())]);
        assert_eq!(team_text(&part, &BTreeMap::new(), None).unwrap(), part.to_toml(), "nothing to seal");
        let signed = team_text(&part, &BTreeMap::new(), Some("senha da equipe")).unwrap();
        let locked =
            crate::team_seal::Locked::read(Some("n2"), &signed).unwrap().expect("signed all the same");
        assert!(locked.open("senha da equipe").unwrap().unwrap().set.is_empty());
    }

    #[test]
    fn the_team_credential_never_takes_the_vault_entry_of_whoever_published() {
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
        let dir = std::env::temp_dir().join(format!("trinect-publish-ids-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("equipe.toml");
        std::fs::write(&file, team_text(&part, &passwords, Some("senha da equipe")).unwrap()).unwrap();
        let source = crate::team::Source::new("n2".into(), "N2".into(), file.to_string_lossy().into_owned());
        let synced = crate::team::sync(&source, &dir.join("state"), &Catalog::default()).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let personal = catalog.folder_credentials["Barcelos"].vault_id();
        let team = synced.merged.folder_credentials[""].vault_id();
        assert_ne!(team, personal, "the sync would write the old sealed password over the personal one");
        assert_eq!(synced.merged.get("pdv1").unwrap().inherited_vaults, std::slice::from_ref(&team));
        let opened = synced.locked.unwrap().open("senha da equipe").unwrap().unwrap();
        assert_eq!(opened.set[0].0, team);
    }

    #[test]
    fn a_subgroup_takes_the_credential_of_the_group_above_it_as_the_root() {
        let mut catalog = Catalog {
            connections: vec![Connection { inherit: true, ..connection("pdv1", "Barcelos/Loja 201") }],
            ..Catalog::default()
        };
        catalog.normalize();
        let mut credential = GroupCredential { id: "g".into(), user: "root".into(), ..Default::default() };
        credential.host_keys = Some(crate::prefs::HostKeys::AcceptNew);
        catalog.set_group_credential("Barcelos", Some(credential));
        let part = team_catalog(&catalog, "Barcelos/Loja 201", &[]);
        let root = &part.folder_credentials[""];
        assert_eq!((root.id.as_str(), root.user.as_str()), ("g", "root"));
        assert_eq!(root.host_keys, Some(crate::prefs::HostKeys::AcceptNew));
        assert_eq!(part.get("pdv1").unwrap().inherited_vaults, ["group-g".to_string()]);
        catalog.set_group_credential(
            "Barcelos/Loja 201",
            Some(GroupCredential { id: "l".into(), user: "suporte".into(), ..Default::default() }),
        );
        let part = team_catalog(&catalog, "Barcelos/Loja 201", &[]);
        assert_eq!(part.folder_credentials[""].user, "suporte", "its own comes first");
    }

    #[test]
    fn a_command_of_the_same_name_outside_the_group_stays_out() {
        let mut catalog = Catalog { connections: vec![connection("pdv1", "Barcelos")], ..Catalog::default() };
        catalog.commands = vec![
            SavedCommand {
                name: "Reiniciar".into(),
                command: "reboot".into(),
                scope: "Servidores".into(),
                ..Default::default()
            },
            SavedCommand {
                name: "Reiniciar".into(),
                command: "systemctl restart pdv".into(),
                scope: "Barcelos".into(),
                ..Default::default()
            },
        ];
        catalog.normalize();
        let part = team_catalog(&catalog, "Barcelos", &offered_commands(&catalog, "Barcelos"));
        let sent: Vec<_> = part.commands.iter().map(|c| (c.command.as_str(), c.scope.as_str())).collect();
        assert_eq!(sent, [("systemctl restart pdv", "")]);
    }

    #[test]
    fn what_is_of_this_computer_stays_out_of_the_team_file() {
        let home_key = std::env::temp_dir().join("id_pdv");
        let mut pdv = connection("pdv1", "Barcelos");
        pdv.ssh.key_file = Some(home_key.clone());
        pdv.ssh.jump = "bastiao".into();
        pdv.vnc.ca_file = "C:/Users/fulano/ca.pem".into();
        pdv.vnc.view_only = Some(true);
        let mut named = connection("pdv2", "Barcelos");
        named.ssh.key_file = Some("id_pdv".into());
        named.ssh.jump = "pdv1".into();
        let mut bastion = connection("bastiao", "Servidores");
        bastion.ssh.user = "ops".into();
        let mut catalog = Catalog { connections: vec![pdv, named, bastion], ..Catalog::default() };
        catalog.normalize();
        catalog.set_group_credential(
            "Barcelos",
            Some(GroupCredential {
                id: "g".into(),
                user: "root".into(),
                auth: crate::catalog::CredentialAuth::Key,
                key_file: Some(home_key),
                jump: "bastiao".into(),
                ..Default::default()
            }),
        );
        let part = team_catalog(&catalog, "Barcelos", &[]);
        let pdv = part.get("pdv1").unwrap();
        assert_eq!(pdv.ssh.key_file, None);
        assert_eq!(pdv.ssh.jump, "ops@bastiao.example:22", "the jump goes as its address");
        assert_eq!((pdv.vnc.ca_file.as_str(), pdv.vnc.view_only), ("", None));
        let named = part.get("pdv2").unwrap();
        assert_eq!(named.ssh.key_file.as_deref(), Some(std::path::Path::new("id_pdv")), "a name alone goes");
        assert_eq!(named.ssh.jump, "pdv1", "a jump inside the group goes by id");
        let root = &part.folder_credentials[""];
        assert_eq!((root.key_file.as_deref(), root.jump.as_str()), (None, "ops@bastiao.example:22"));
    }
}
