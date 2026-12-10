//! Team catalogs: a catalog TOML, as "Exportar catálogo" writes it, read
//! from an `http(s)://` address or a path (local or of the network) and
//! shown in the sidebar under groups prefixed with `@<id>/`. The app never
//! writes the team file: whoever keeps it publishes it. Synced when the
//! app opens and when the user asks.
//!
//! Each team keeps, under `teams/<id>/` of the configuration folder,
//! `local.toml` (the copy shown, with what this person changed here) and
//! `base.toml` (the team file as of the last sync). A field that differs
//! between the two was changed here and keeps its value at the next sync.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::catalog::{self, Catalog, Connection, FOLDER_SEPARATOR};
use crate::i18n::t;

/// Group of the team connections the team file leaves without one, as
/// `addTeam` of the mockup.
pub const DEFAULT_GROUP: &str = "Geral";

#[derive(Debug, Clone, Eq, Serialize, Deserialize)]
pub struct Source {
    pub id: String,
    pub name: String,
    /// `http(s)://` address or path of the team file.
    #[serde(rename = "src")]
    pub source: String,
    /// Unix seconds of the last sync that ended well.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub synced: Option<u64>,
    /// `kind` of the teams of Trinect 1.0. Of those, only `folder` read a
    /// catalog TOML; the others (`git`, `csv`, `url`, `command`) are
    /// removed when the app opens.
    #[serde(default, rename = "kind", skip_serializing)]
    legacy_kind: Option<String>,
    /// `local.toml` did not load at startup. The team then has no
    /// connections here, so it is neither written nor synced: an empty
    /// copy would read, at the next sync, as every change made here gone.
    #[serde(skip)]
    pub unloaded: bool,
}

/// `unloaded` is of this process alone; the files never hold it, so two
/// windows comparing their team lists must not see it as a change.
impl PartialEq for Source {
    fn eq(&self, other: &Self) -> bool {
        (&self.id, &self.name, &self.source, self.synced, &self.legacy_kind)
            == (&other.id, &other.name, &other.source, other.synced, &other.legacy_kind)
    }
}

impl Source {
    pub fn new(id: String, name: String, source: String) -> Self {
        Self { id, name, source, synced: None, legacy_kind: None, unloaded: false }
    }

    /// `@id`, the root of its groups in the app catalog.
    pub fn root(&self) -> String {
        format!("@{}", self.id)
    }

    /// A team of Trinect 1.0 read from git, a sheet, a list at an address
    /// or a command, sources this version no longer reads.
    pub fn is_legacy(&self) -> bool {
        self.legacy_kind.as_deref().is_some_and(|kind| kind != "folder")
    }
}

/// The team id of a group path as `@n2/Filial Norte`.
pub fn team_id(folder: &str) -> Option<&str> {
    folder.strip_prefix('@').map(|rest| rest.split(FOLDER_SEPARATOR).next().unwrap_or(rest))
}

/// `@n2/Filial Norte` as `Filial Norte`, the path inside the team file;
/// `@n2` alone, the root of the team, as the empty path.
pub fn inner_folder(folder: &str) -> &str {
    match folder.strip_prefix('@') {
        Some(rest) => rest.split_once(FOLDER_SEPARATOR).map_or("", |(_, inner)| inner),
        None => folder,
    }
}

/// Where a connection of the team file lands: one at the root of the file
/// goes to `DEFAULT_GROUP`, since `@id` alone is the head of the team.
fn prefixed(id: &str, folder: &str) -> String {
    let folder = if folder.is_empty() { DEFAULT_GROUP } else { folder };
    format!("@{id}{FOLDER_SEPARATOR}{folder}")
}

/// Where a group setting or a command scope of the team file lands: the
/// root of the file is `@id`, which holds every group of the team.
fn scoped(id: &str, folder: &str) -> String {
    if folder.is_empty() { format!("@{id}") } else { format!("@{id}{FOLDER_SEPARATOR}{folder}") }
}

/// Start of the vault id of a group credential a person set on a group of
/// a team, apart from the ids the team file brings.
const OWN_CREDENTIAL: &str = "own-";

pub fn own_credential_id() -> String {
    format!("{OWN_CREDENTIAL}{}", catalog::new_id())
}

/// A group credential set here, not one of the team file.
pub fn is_own_credential(credential: &catalog::GroupCredential) -> bool {
    credential.id.starts_with(OWN_CREDENTIAL)
}

/// The id a group credential of the file of team `team` takes here: the
/// file comes from someone else, and the same id in a catalog of here, as
/// that of whoever published it, would have its passwords written over.
pub fn credential_id(team: &str, id: &str) -> String {
    format!("{team}-{id}")
}

/// The connection as the team file has it: the favorite and the last use
/// are of each person.
pub fn shared(connection: &Connection) -> Connection {
    Connection { favorite: false, last_used: None, ..connection.clone() }
}

/// The connection as a person may adjust it here: favorite and last use
/// are always of each person, and a connection that inherits takes its
/// login from the credential of its group, which may be one set here.
fn adjustable(connection: &Connection) -> Connection {
    let mut adjustable = shared(connection);
    if adjustable.inherit && !adjustable.inherited_vaults.is_empty() {
        adjustable.ssh.user.clear();
        adjustable.ssh.key_file = None;
        adjustable.ssh.jump.clear();
    }
    // Worked out from the group credentials, which may be one set here.
    adjustable.inherited_vaults.clear();
    adjustable.group_forwards.clear();
    adjustable.group_host_keys = None;
    adjustable
}

/// Connection `id` of `local` (the copy here, as `part` gives it) has a
/// field changed here that differs from `base`, the team file of the last
/// sync: "ajustada localmente".
pub fn adjusted(base: &Catalog, local: &Catalog, id: &str) -> bool {
    match (base.get(id), local.get(id)) {
        (Some(team), Some(mine)) => adjustable(team) != adjustable(mine),
        _ => false,
    }
}

/// Connection `id` as the team file of the last sync has it, where
/// `current` shows it: "Voltar ao da equipe". Favorite and last use stay.
pub fn reverted(base: &Catalog, current: &Connection) -> Option<Connection> {
    let team = base.get(&current.id)?;
    Some(Connection {
        folder: current.folder.clone(),
        favorite: current.favorite,
        last_used: current.last_used,
        ..team.clone()
    })
}

/// The personal connections with the host and ports of a connection of
/// team `team`, each with that one: offered to leave when one joins the
/// team. Two containers on one host differ by the port; none when the
/// team has more than one such connection.
pub fn duplicates(catalog: &Catalog, team: &str) -> Vec<(String, String)> {
    let theirs: Vec<&Connection> =
        catalog.connections.iter().filter(|connection| team_id(&connection.folder) == Some(team)).collect();
    catalog
        .connections
        .iter()
        .filter(|mine| team_id(&mine.folder).is_none() && !mine.host.trim().is_empty())
        .filter_map(|mine| {
            let ports = |c: &Connection| (c.ssh.port, c.vnc.port);
            let same: Vec<&Connection> = theirs
                .iter()
                .copied()
                .filter(|team| team.host.trim().eq_ignore_ascii_case(mine.host.trim()))
                .filter(|team| ports(team) == ports(mine))
                .collect();
            match same.as_slice() {
                [found] => Some((mine.id.clone(), found.id.clone())),
                _ => None,
            }
        })
        .collect()
}

/// Takes out the personal connections of `pairs` (see `duplicates`),
/// their favorite and last use passing to the team connection, and the
/// personal groups they leave empty, unless something else is kept for
/// that group (a credential, a command, a publish). Returns the ids
/// taken out.
pub fn migrate(catalog: &mut Catalog, pairs: &[(String, String)]) -> Vec<String> {
    let mut removed = Vec::new();
    let mut left = std::collections::BTreeSet::new();
    for (mine, theirs) in pairs {
        let Some(personal) = catalog.get(mine).filter(|c| team_id(&c.folder).is_none()).cloned() else {
            continue;
        };
        let Some(team) = catalog.connections.iter_mut().find(|c| c.id == *theirs) else { continue };
        team.favorite |= personal.favorite;
        team.last_used = team.last_used.max(personal.last_used);
        catalog.remove(mine);
        let mut folder = personal.folder.as_str();
        while !folder.is_empty() {
            left.insert(folder.to_string());
            folder = folder.rsplit_once(FOLDER_SEPARATOR).map_or("", |(parent, _)| parent);
        }
        removed.push(mine.clone());
    }
    // Deepest first, so a parent sees its subgroups already gone.
    let mut folders: Vec<String> = left.into_iter().collect();
    folders.sort_by_key(|folder| std::cmp::Reverse(folder.matches(FOLDER_SEPARATOR).count()));
    for folder in folders {
        let within = |path: &str| catalog::is_within(path, &folder);
        let kept = catalog.connections.iter().any(|c| c.in_folder(&folder))
            || catalog.folders.iter().any(|path| *path != folder && within(path))
            || catalog.folder_credentials.keys().any(|path| within(path))
            || catalog.publish.keys().any(|path| within(path))
            || catalog.commands.iter().any(|command| !command.scope.is_empty() && within(&command.scope));
        if !kept {
            catalog.delete_folder(&folder, "");
        }
    }
    catalog.normalize();
    removed
}

/// The team file as of the last sync.
pub fn load_base(team_dir: &Path) -> Result<Catalog, String> {
    Catalog::load(&team_dir.join("base.toml"))
}

/// The part of the app catalog that belongs to team `id`, with the paths
/// inside the team file.
pub fn part(catalog: &Catalog, id: &str) -> Catalog {
    let mine = |folder: &str| team_id(folder) == Some(id);
    let mut part = Catalog {
        folders: catalog.folders.iter().filter(|f| mine(f)).map(|f| inner_folder(f).to_string()).collect(),
        folder_colors: catalog.folder_colors.iter().filter(|(f, _)| mine(f)).map(inner).collect(),
        folder_credentials: catalog.folder_credentials.iter().filter(|(f, _)| mine(f)).map(inner).collect(),
        folder_sftp: catalog.folder_sftp.iter().filter(|(f, _)| mine(f)).map(inner).collect(),
        connections: catalog
            .connections
            .iter()
            .filter(|c| mine(&c.folder))
            .map(|c| Connection { folder: inner_folder(&c.folder).to_string(), ..c.clone() })
            .collect(),
        commands: catalog
            .commands
            .iter()
            .filter(|command| mine(&command.scope))
            .map(|command| catalog::SavedCommand {
                scope: inner_folder(&command.scope).to_string(),
                ..command.clone()
            })
            .collect(),
        ..Catalog::default()
    };
    part.normalize();
    part
}

/// A group setting of the app catalog keyed by its path inside the team.
fn inner<T: Clone>((folder, value): (&String, &T)) -> (String, T) {
    (inner_folder(folder).to_string(), value.clone())
}

/// Takes every group, group setting, command and connection of team `id`
/// out of the app catalog. "Abrir em Só ver" stays: it is of this person.
pub fn detach(catalog: &mut Catalog, id: &str) {
    let mine = |folder: &str| team_id(folder) == Some(id);
    catalog.connections.retain(|c| !mine(&c.folder));
    catalog.folders.retain(|f| !mine(f));
    catalog.folder_colors.retain(|f, _| !mine(f));
    catalog.folder_credentials.retain(|f, _| !mine(f));
    catalog.folder_sftp.retain(|f, _| !mine(f));
    catalog.commands.retain(|command| !mine(&command.scope));
}

/// The vault ids of the group credentials of team `id`, those of the team
/// file and those set here, which leave with the team; an id also used
/// outside the team stays.
pub fn vault_ids(catalog: &Catalog, id: &str) -> Vec<String> {
    let outside: Vec<&str> = catalog
        .folder_credentials
        .iter()
        .filter(|(folder, _)| team_id(folder) != Some(id))
        .map(|(_, credential)| credential.id.as_str())
        .collect();
    part(catalog, id)
        .folder_credentials
        .values()
        .filter(|credential| !credential.id.is_empty() && !outside.contains(&credential.id.as_str()))
        .map(catalog::GroupCredential::vault_id)
        .collect()
}

/// Puts `part` in the app catalog as team `id`, in place of what it had.
/// A connection whose id is already a personal one keeps the personal.
pub fn attach(catalog: &mut Catalog, id: &str, part: &Catalog) {
    detach(catalog, id);
    catalog.folders.extend(part.folders.iter().map(|f| prefixed(id, f)));
    catalog.folder_colors.extend(part.folder_colors.iter().map(|(f, c)| (prefixed(id, f), c.clone())));
    catalog
        .folder_credentials
        .extend(part.folder_credentials.iter().map(|(f, c)| (scoped(id, f), c.clone())));
    catalog.folder_sftp.extend(part.folder_sftp.iter().map(|(f, s)| (scoped(id, f), s.clone())));
    catalog.commands.extend(
        part.commands
            .iter()
            .map(|command| catalog::SavedCommand { scope: scoped(id, &command.scope), ..command.clone() }),
    );
    for connection in &part.connections {
        if catalog.get(&connection.id).is_none() {
            catalog
                .connections
                .push(Connection { folder: prefixed(id, &connection.folder), ..connection.clone() });
        }
    }
    catalog.normalize();
}

/// The team file `remote` as it shows here. Which connections, groups and
/// commands exist comes from the team; a field of a connection that
/// differs between `local` (the copy here) and `base` (the team file at
/// the last sync) was changed here and keeps the value of here, and so
/// does a group credential set here. The favorite and the last use are
/// always of here.
pub fn merge(base: &Catalog, local: &Catalog, remote: &Catalog) -> Catalog {
    let mut merged = remote.clone();
    for connection in &mut merged.connections {
        let Some(mine) = local.get(&connection.id) else { continue };
        if let Some(old) = base.get(&connection.id) {
            *connection = catalog::merge_connection(&shared(old), &shared(mine), connection);
        }
        connection.favorite = mine.favorite;
        connection.last_used = mine.last_used;
    }
    for (group, mine) in &local.folder_credentials {
        if base.folder_credentials.get(group) != Some(mine) {
            merged.folder_credentials.insert(group.clone(), mine.clone());
        }
    }
    merged.normalize();
    merged
}

/// Where a team keeps its files in the configuration folder.
pub fn dir(config_dir: &Path, id: &str) -> PathBuf {
    config_dir.join("teams").join(id)
}

/// A missing `local.toml` is rebuilt from `base.toml`, the team file as of
/// the last sync.
pub fn load_local(team_dir: &Path) -> Result<Catalog, String> {
    let local = local_path(team_dir);
    if !local.exists() {
        return Catalog::load(&team_dir.join("base.toml"));
    }
    Catalog::load(&local)
}

pub fn local_path(team_dir: &Path) -> PathBuf {
    team_dir.join("local.toml")
}

/// `local.toml` as a store, so a save merges what another Trinect window
/// wrote there since this one read it.
pub fn open_local(team_dir: &Path) -> Result<(catalog::Store<Catalog>, Catalog), String> {
    catalog::Store::read(local_path(team_dir), |_| load_local(team_dir))
}

/// Writes the team file a sync read as the base of the next merge. The
/// interface calls it after `local.toml` holds the sync's result: a base
/// ahead of the local copy would read, at the next sync, the fields that
/// came from the team as changed here.
pub fn save_base(team_dir: &Path, synced: &Synced) -> Result<(), String> {
    synced.base.save(&team_dir.join("base.toml"))
}

/// What one sync read, sent back to the interface.
#[derive(Debug, Clone, PartialEq)]
pub struct Synced {
    /// The new local copy.
    pub merged: Catalog,
    /// The team file as read, the new `base.toml`, for `save_base`.
    pub base: Catalog,
    /// The sealed group passwords of the team file.
    pub locked: Option<crate::team_seal::Locked>,
    /// What became of them, once the caller tried the vault.
    pub unlock: Option<crate::team_seal::Unlock>,
}

/// Reads the team file and merges it with `local`. `local.toml` and
/// `base.toml` are left to the interface: this runs while the user may
/// change the team copy, and a write here would drop that change.
pub fn sync(source: &Source, team_dir: &Path, local: &Catalog) -> Result<Synced, String> {
    let base = load_base(team_dir)?;
    let (remote, locked) = fetch(&source.id, &source.source)?;
    Ok(Synced { merged: merge(&base, local, &remote), base: remote, locked, unlock: None })
}

/// The source is read over HTTP, not as a path.
fn is_address(source: &str) -> bool {
    let lower = source.trim().to_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

/// The team file at `source`, without what is of each person, and its
/// sealed passwords. A file that is not there is an error, never an empty
/// team: a share not mounted would read as every team connection gone.
fn fetch(team: &str, source: &str) -> Result<(Catalog, Option<crate::team_seal::Locked>), String> {
    let text = if is_address(source) {
        crate::http::get_text(source.trim())?
    } else {
        let file = catalog::expand_home(source);
        std::fs::read_to_string(&file).map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => format!("{}: {}", file.display(), t!("team-file-missing")),
            _ => format!("{}: {error}", file.display()),
        })?
    };
    let text = text.trim_start_matches('\u{feff}');
    // A file being written at this moment reads empty: not an empty team.
    if text.trim().is_empty() {
        return Err(format!("{}: {}", source.trim(), t!("team-file-empty")));
    }
    let mut remote = Catalog::from_toml(text).map_err(|error| format!("{}: {error}", source.trim()))?;
    let locked = crate::team_seal::Locked::read(Some(team), text)
        .map_err(|error| format!("{}: {error}", source.trim()))?;
    remote.teams.clear();
    remote.view_only_folders.clear();
    remote.publish.clear();
    for credential in remote.folder_credentials.values_mut() {
        credential.id = credential_id(team, &credential.id);
    }
    remote.connections = remote.connections.iter().map(shared).collect();
    // As `attach` shows them, so the copy here and the file compare the
    // same folder.
    for connection in &mut remote.connections {
        if connection.folder.is_empty() {
            connection.folder = DEFAULT_GROUP.to_string();
        }
    }
    remote.normalize();
    Ok((remote, locked))
}

/// What a sync changed here, by connection name, for the notice after it.
/// Favorites and last use are of each person and never count.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Changes {
    pub added: Vec<String>,
    pub changed: Vec<String>,
    pub removed: Vec<String>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.changed.is_empty() && self.removed.is_empty()
    }
}

pub fn changes(before: &Catalog, after: &Catalog) -> Changes {
    let label = |connection: &Connection| {
        if connection.name.is_empty() { connection.host.clone() } else { connection.name.clone() }
    };
    let mut found = Changes::default();
    for connection in &after.connections {
        match before.get(&connection.id) {
            None => found.added.push(label(connection)),
            Some(old) if shared(old) != shared(connection) => found.changed.push(label(connection)),
            Some(_) => {}
        }
    }
    for connection in &before.connections {
        if after.get(&connection.id).is_none() {
            found.removed.push(label(connection));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{GroupCredential, SavedCommand, Services, SshSettings};

    fn conn(id: &str, folder: &str, port: u16) -> Connection {
        Connection {
            id: id.into(),
            name: format!("Estação {id}"),
            host: "192.0.2.20".into(),
            folder: folder.into(),
            services: Services { sftp: false, vnc: false, ssh: true },
            ssh: SshSettings { port, user: "admin".into(), ..Default::default() },
            ..Connection::new()
        }
    }

    fn cat(connections: Vec<Connection>) -> Catalog {
        let mut catalog = Catalog { connections, ..Catalog::default() };
        catalog.normalize();
        catalog
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("trinect-team-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn team(file: &Path) -> Source {
        Source::new("n2".into(), "N2".into(), file.to_string_lossy().into_owned())
    }

    /// `sync`, then the files written as the interface writes them.
    fn sync_here(source: &Source, team_dir: &Path, local: &Catalog) -> Result<Synced, String> {
        let synced = sync(source, team_dir, local)?;
        synced.merged.save(&local_path(team_dir)).unwrap();
        save_base(team_dir, &synced).unwrap();
        Ok(synced)
    }

    #[test]
    fn a_sync_leaves_both_copies_to_the_interface() {
        let dir = temp("local-untouched");
        let file = dir.join("equipe.toml");
        let source = team(&file);
        let team_dir = dir.join("state");
        cat(vec![conn("a", "Rede", 22)]).save(&file).unwrap();
        let first = sync_here(&source, &team_dir, &Catalog::default()).unwrap();
        let mut favorite = first.merged.clone();
        favorite.connections[0].favorite = true;
        favorite.save(&local_path(&team_dir)).unwrap();
        let base_before = std::fs::read_to_string(team_dir.join("base.toml")).unwrap();
        cat(vec![conn("a", "Rede", 22), conn("b", "Rede", 22)]).save(&file).unwrap();
        let synced = sync(&source, &team_dir, &first.merged).unwrap();
        assert!(synced.merged.get("b").is_some());
        assert!(load_local(&team_dir).unwrap().get("a").unwrap().favorite);
        assert_eq!(std::fs::read_to_string(team_dir.join("base.toml")).unwrap(), base_before);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_field_changed_here_wins_over_the_team_and_the_rest_follows_it() {
        let base = cat(vec![conn("a", "Rede", 22), conn("b", "Rede", 22), conn("c", "Rede", 22)]);
        // Here: the port of a, and b a favorite.
        let mut local = base.clone();
        local.connections[0].ssh.port = 2201;
        local.connections[1].favorite = true;
        // The team: the name and the port of a, the user of b, c gone, d new.
        let mut a = conn("a", "Rede", 2222);
        a.name = "Caixa 1".into();
        let mut b = conn("b", "Rede", 22);
        b.ssh.user = "root".into();
        let remote = cat(vec![a, b, conn("d", "Lab", 22)]);
        let merged = merge(&base, &local, &remote);
        let a = merged.get("a").unwrap();
        assert_eq!((a.name.as_str(), a.ssh.port), ("Caixa 1", 2201));
        let b = merged.get("b").unwrap();
        assert_eq!((b.ssh.user.as_str(), b.favorite), ("root", true));
        assert!(merged.get("c").is_none(), "gone from the team, gone here");
        assert!(merged.get("d").is_some());
        // Back to the team value: the field follows the team again.
        let back = merge(&remote, &merged, &remote);
        assert_eq!(back.get("a").unwrap().ssh.port, 2201);
        let mut reset = merged.clone();
        reset.connections.iter_mut().find(|c| c.id == "a").unwrap().ssh.port = 2222;
        let mut later = remote.clone();
        later.connections.iter_mut().find(|c| c.id == "a").unwrap().ssh.port = 2300;
        assert_eq!(merge(&remote, &reset, &later).get("a").unwrap().ssh.port, 2300);
    }

    #[test]
    fn a_group_credential_set_here_stays_and_the_team_one_follows_the_file() {
        let credential =
            |user: &str| GroupCredential { id: user.into(), user: user.into(), ..Default::default() };
        let mut base = cat(vec![conn("a", "Loja 1", 22), conn("b", "Loja 2", 22)]);
        base.folder_credentials.insert(String::new(), credential("root"));
        base.normalize();
        let mut local = base.clone();
        local.folder_credentials.insert("Loja 2".into(), credential("suporte"));
        let mut remote = base.clone();
        remote.folder_credentials.insert(String::new(), credential("admin"));
        let merged = merge(&base, &local, &remote);
        assert_eq!(merged.folder_credentials[""].user, "admin");
        assert_eq!(merged.folder_credentials["Loja 2"].user, "suporte");
    }

    #[test]
    fn a_missing_local_copy_is_rebuilt_from_the_last_sync() {
        let dir = temp("local-missing");
        let file = dir.join("catalog.toml");
        let team_dir = dir.join("state");
        let shared = cat(vec![conn("a", "Rede", 22), conn("b", "Rede", 22)]);
        shared.save(&file).unwrap();
        shared.save(&team_dir.join("base.toml")).unwrap();
        let local = load_local(&team_dir).unwrap();
        assert_eq!(local.connections.len(), 2, "rebuilt from base.toml");
        let synced = sync_here(&team(&file), &team_dir, &local).unwrap();
        assert_eq!(synced.merged.connections.len(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn attach_and_part_round_trip_under_the_team_prefix() {
        let mut app = cat(vec![conn("p", "Filiais", 22)]);
        let mut shared = cat(vec![conn("t1", "Filial Norte", 22), conn("t2", "", 22)]);
        shared
            .folder_credentials
            .insert(String::new(), GroupCredential { user: "root".into(), ..Default::default() });
        shared.commands = vec![
            SavedCommand { name: "Todas".into(), command: "uptime".into(), ..Default::default() },
            SavedCommand {
                name: "Norte".into(),
                command: "df".into(),
                scope: "Filial Norte".into(),
                ..Default::default()
            },
        ];
        shared.normalize();
        attach(&mut app, "n2", &shared);
        assert_eq!(app.folders, ["@n2/Filial Norte", "@n2/Geral", "Filiais"]);
        assert_eq!(app.get("t1").unwrap().folder, "@n2/Filial Norte");
        assert!(app.folder_credentials.contains_key("@n2"));
        let scopes: Vec<&str> = app.commands.iter().map(|c| c.scope.as_str()).collect();
        assert_eq!(scopes, ["@n2", "@n2/Filial Norte"]);
        assert!(app.commands[0].applies_to("@n2/Geral") && !app.commands[0].applies_to("Filiais"));
        let back = part(&app, "n2");
        assert_eq!(back.get("t2").unwrap().folder, "Geral");
        assert_eq!(back.connections.len(), 2);
        assert_eq!(back.folder_credentials[""].user, "root");
        assert_eq!(back.commands, shared.commands);
        detach(&mut app, "n2");
        assert_eq!((app.connections.len(), app.folders.len()), (1, 1));
        assert!(app.folder_credentials.is_empty() && app.commands.is_empty());
        assert_eq!(
            (team_id("@n2/Filial Norte"), inner_folder("@n2/Filial Norte/A")),
            (Some("n2"), "Filial Norte/A")
        );
    }

    #[test]
    fn the_passwords_of_a_team_leave_with_it_and_those_used_outside_stay() {
        let credential =
            |id: &str| GroupCredential { id: id.into(), user: "root".into(), ..Default::default() };
        let mut app = cat(vec![
            conn("p", "Filiais", 22),
            conn("t1", "@n2/Loja 1", 22),
            conn("t2", "@n2/Loja 2", 22),
            conn("u1", "@n3/Loja 1", 22),
        ]);
        app.folder_credentials.insert("Filiais".into(), credential("comum"));
        app.folder_credentials.insert("@n2".into(), credential("n2-g"));
        app.folder_credentials.insert("@n2/Loja 1".into(), credential("own-1"));
        app.folder_credentials.insert("@n2/Loja 2".into(), credential("comum"));
        app.folder_credentials.insert("@n3".into(), credential("n3-g"));
        app.normalize();
        assert_eq!(vault_ids(&app, "n2"), ["group-n2-g", "group-own-1"]);
    }

    #[test]
    fn a_connection_changed_here_shows_adjusted_and_goes_back_to_the_team() {
        let mut base =
            cat(vec![Connection { inherit: true, ..conn("a", "Rede", 22) }, conn("b", "Rede", 22)]);
        let credential = |id: &str, user: &str| GroupCredential {
            id: id.into(),
            user: user.into(),
            host_keys: Some(crate::prefs::HostKeys::AcceptNew),
            ..Default::default()
        };
        base.folder_credentials.insert(String::new(), credential("n2-g", "root"));
        base.normalize();
        let mut local = base.clone();
        local.connections[1].favorite = true;
        // A credential of one's own on the team root gives another login,
        // vault and host keys: not a change of the connections.
        local.folder_credentials.insert(String::new(), credential("own-1", "suporte"));
        local.normalize();
        assert_eq!(local.get("a").unwrap().ssh.user, "suporte");
        assert!(!adjusted(&base, &local, "a") && !adjusted(&base, &local, "b"));
        local.connections[1].ssh.port = 2201;
        assert!(adjusted(&base, &local, "b"));
        let shown = Connection { folder: "@n2/Rede".into(), ..local.connections[1].clone() };
        let back = reverted(&base, &shown).unwrap();
        assert_eq!((back.ssh.port, back.folder.as_str(), back.favorite), (22, "@n2/Rede", true));
    }

    #[test]
    fn the_personal_copies_of_team_machines_leave_with_their_empty_groups() {
        let mut app = cat(vec![
            Connection { favorite: true, last_used: Some(7), ..conn("p1", "Lojas/Loja 1", 22) },
            Connection { host: "192.0.2.99".into(), ..conn("p2", "Lojas/Loja 2", 22) },
            Connection { host: "192.0.2.50".into(), ..conn("p5", "Lojas/Loja 2", 2200) },
            Connection { host: "192.0.2.50".into(), ..conn("p3", "Outra", 22) },
            conn("p4", "Mantida", 22),
        ]);
        app.folder_credentials.insert(
            "Mantida".into(),
            GroupCredential { id: "m".into(), user: "root".into(), ..Default::default() },
        );
        let mut team = cat(vec![
            conn("t1", "Loja 1", 22),
            Connection { host: "192.0.2.50".into(), ..conn("t2", "A", 22) },
            Connection { host: "192.0.2.50".into(), ..conn("t3", "B", 2222) },
        ]);
        team.normalize();
        attach(&mut app, "n2", &team);
        // p1 and p4 share the host of t1; p3 that of t2 and t3, told apart
        // by the port; p5 has that host on a port of none of them.
        let pairs = duplicates(&app, "n2");
        assert_eq!(
            pairs,
            [("p1".into(), "t1".into()), ("p3".into(), "t2".into()), ("p4".into(), "t1".into())]
        );
        let removed = migrate(&mut app, &pairs);
        assert_eq!(removed, ["p1", "p3", "p4"]);
        let t1 = app.get("t1").unwrap();
        assert_eq!((t1.favorite, t1.last_used), (true, Some(7)));
        assert!(
            app.folders.contains(&"Lojas/Loja 2".to_string()) && app.folders.contains(&"Lojas".to_string())
        );
        assert!(!app.folders.iter().any(|f| f == "Lojas/Loja 1" || f == "Outra"));
        assert!(app.folders.contains(&"Mantida".to_string()), "its credential keeps it");
    }

    #[test]
    fn team_connections_follow_the_credential_of_the_team_root() {
        let mut app = Catalog::default();
        let mut shared = cat(vec![Connection { inherit: true, ..conn("t1", "Loja 1", 22) }]);
        let root = GroupCredential { id: "g".into(), user: "root".into(), ..Default::default() };
        shared.folder_credentials.insert(String::new(), root);
        shared.normalize();
        assert_eq!(shared.connections[0].ssh.user, "root", "inside the team file");
        attach(&mut app, "n2", &shared);
        let t1 = app.get("t1").unwrap();
        assert_eq!(
            (t1.ssh.user.as_str(), t1.inherited_vaults.as_slice()),
            ("root", ["group-g".to_string()].as_slice())
        );
    }

    #[test]
    fn the_team_file_is_read_and_never_written() {
        let dir = temp("ro");
        let file = dir.join("catalog.toml");
        let text = cat(vec![conn("a", "Rede", 22)]).to_toml();
        std::fs::write(&file, &text).unwrap();
        let team_dir = dir.join("state");
        let first = sync_here(&team(&file), &team_dir, &Catalog::default()).unwrap();
        let mut local = first.merged;
        local.connections[0].ssh.port = 2201;
        local.connections.push(conn("b", "Rede", 22));
        let second = sync_here(&team(&file), &team_dir, &local).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        assert!(second.merged.get("b").is_none(), "only the team adds connections");
        assert_eq!(second.merged.get("a").unwrap().ssh.port, 2201);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_team_file_that_is_gone_is_an_error_and_removes_nothing() {
        let dir = temp("gone");
        let file = dir.join("catalog.toml");
        cat(vec![conn("a", "Rede", 22)]).save(&file).unwrap();
        let team_dir = dir.join("state");
        let first = sync_here(&team(&file), &team_dir, &Catalog::default()).unwrap();
        std::fs::remove_file(&file).unwrap();
        let error = sync(&team(&file), &team_dir, &first.merged).unwrap_err();
        assert!(error.contains(&t!("team-file-missing")), "{error}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_connection_at_the_root_of_the_file_follows_the_team_when_it_moves() {
        let dir = temp("root");
        let file = dir.join("catalog.toml");
        let team_dir = dir.join("state");
        cat(vec![conn("a", "", 22)]).save(&file).unwrap();
        let first = sync_here(&team(&file), &team_dir, &Catalog::default()).unwrap();
        assert_eq!(first.merged.get("a").unwrap().folder, DEFAULT_GROUP);
        let mut shown = Catalog::default();
        attach(&mut shown, "n2", &first.merged);
        let local = part(&shown, "n2");
        cat(vec![conn("a", "Loja 1", 22)]).save(&file).unwrap();
        let second = sync_here(&team(&file), &team_dir, &local).unwrap();
        assert_eq!(second.merged.get("a").unwrap().folder, "Loja 1");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_empty_team_file_is_an_error() {
        let dir = temp("empty");
        let file = dir.join("catalog.toml");
        std::fs::write(&file, "\n").unwrap();
        let error = sync(&team(&file), &dir.join("state"), &Catalog::default()).unwrap_err();
        assert!(error.contains(&t!("team-file-empty")), "{error}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn personal_fields_of_the_team_file_are_left_out() {
        let dir = temp("personal");
        let file = dir.join("catalog.toml");
        let mut shared =
            cat(vec![Connection { favorite: true, last_used: Some(9), ..conn("a", "Rede", 22) }]);
        shared.view_only_folders.insert("Rede".into());
        shared.publish.insert("Rede".into(), crate::team_publish::Publish::default());
        shared.save(&file).unwrap();
        let synced = sync(&team(&file), &dir.join("state"), &Catalog::default()).unwrap();
        let a = synced.merged.get("a").unwrap();
        assert_eq!((a.favorite, a.last_used), (false, None));
        assert!(synced.merged.view_only_folders.is_empty());
        assert!(synced.merged.publish.is_empty(), "where whoever published it writes");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_team_file_is_read_from_an_address() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let mut shared = cat(vec![conn("a", "Loja 1", 22)]);
        shared.folder_colors.insert("Loja 1".into(), "#0f8b8d".into());
        let body = shared.to_toml();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 1024];
            let _ = stream.read(&mut request).unwrap();
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(reply.as_bytes()).unwrap();
        });
        let dir = temp("url");
        let source = Source::new("n2".into(), "N2".into(), format!("http://{address}/equipe.toml"));
        let synced = sync(&source, &dir.join("state"), &Catalog::default()).unwrap();
        server.join().unwrap();
        assert_eq!(synced.merged.connections[0].host, "192.0.2.20");
        assert_eq!(synced.merged.folder_colors["Loja 1"], "#0f8b8d");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn teams_of_trinect_1_0_read_and_only_a_folder_stays() {
        let catalog = Catalog::from_toml(
            "[[team]]\nid = \"a\"\nname = \"A\"\nkind = \"folder\"\nsrc = \"/mnt/a.toml\"\nmode = \"rw\"\n\n\
             [[team]]\nid = \"b\"\nname = \"B\"\nkind = \"git\"\nsrc = \"https://git.example.org/b.git\"\nmode = \"rw\"\n",
        )
        .unwrap();
        let legacy: Vec<bool> = catalog.teams.iter().map(Source::is_legacy).collect();
        assert_eq!(legacy, [false, true]);
        let written = catalog.to_toml();
        assert!(!written.contains("kind") && !written.contains("mode"), "{written}");
    }

    #[test]
    fn the_notice_names_what_enters_changes_and_leaves() {
        let before = cat(vec![conn("a", "Rede", 22), conn("b", "Rede", 22), conn("c", "Rede", 22)]);
        let mut after = cat(vec![conn("a", "Rede", 22), conn("b", "Rede", 2222), conn("d", "Rede", 22)]);
        // A favorite is of each person: no change.
        after.connections[0].favorite = true;
        let found = changes(&before, &after);
        let names = |ids: &[&str]| -> Vec<String> {
            ids.iter().map(|id| before.get(id).or(after.get(id)).unwrap().name.clone()).collect()
        };
        assert_eq!(found.added, names(&["d"]));
        assert_eq!(found.changed, names(&["b"]));
        assert_eq!(found.removed, names(&["c"]));
        assert!(changes(&before, &before).is_empty());
    }
}
