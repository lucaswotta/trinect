//! The connection catalog: folders, tags and services per host, stored as
//! TOML without any secret. Passwords live in the system vault (`vault`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Deserializer, Serialize};

use crate::prefs::HostKeys;

/// Layout version written at the top of every catalog file. A file of a
/// later version is refused instead of read without what it added.
pub const FORMAT: u32 = 1;

pub const DEFAULT_VNC_PORT: u16 = 5900;
pub const DEFAULT_SSH_PORT: u16 = 22;
/// Separates the levels of a folder path, as in "Filiais/Filial 117".
pub const FOLDER_SEPARATOR: char = '/';

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Catalog {
    /// Every folder, also the empty ones; folders of connections are added
    /// by `normalize`.
    #[serde(default)]
    pub folders: Vec<String>,
    /// Groups whose sessions open in "Só ver", and so do those of their
    /// subgroups; a connection may say otherwise (`VncSettings::view_only`).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub view_only_folders: BTreeSet<String>,
    /// Color picked for a group, as "#rrggbb"; groups without one take a
    /// color of the theme.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub folder_colors: BTreeMap<String, String>,
    /// Default SSH login of a group, which its connections and those of
    /// its subgroups may inherit.
    #[serde(default, rename = "folder_credential", skip_serializing_if = "BTreeMap::is_empty")]
    pub folder_credentials: BTreeMap<String, GroupCredential>,
    /// Folder the SFTP tree of a group opens in, for the connections of
    /// the group and of its subgroups that have none of their own.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub folder_sftp: BTreeMap<String, SftpStart>,
    #[serde(default, rename = "connection")]
    pub connections: Vec<Connection>,
    /// Saved commands, offered in the terminal and in "run on several".
    #[serde(
        default,
        rename = "command",
        skip_serializing_if = "Vec::is_empty",
        serialize_with = "without_blank_commands"
    )]
    pub commands: Vec<SavedCommand>,
    /// Team catalogs; their connections are kept apart (`team`) and shown
    /// under groups prefixed with `@<id>/`.
    #[serde(default, rename = "team", skip_serializing_if = "Vec::is_empty")]
    pub teams: Vec<crate::team::Source>,
    /// Where each group was last published for a team.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub publish: BTreeMap<String, crate::team_publish::Publish>,
}

/// A command saved for every connection (`scope` empty) or for a group and
/// its subgroups.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct SavedCommand {
    pub name: String,
    #[serde(rename = "cmd")]
    pub command: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub scope: String,
    /// Written in the prompt without Enter, for the user to check first.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub paste: bool,
    /// Asks before running even without a dangerous word.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub confirm: bool,
}

impl SavedCommand {
    pub fn applies_to(&self, folder: &str) -> bool {
        self.scope.is_empty()
            || folder == self.scope
            || folder.strip_prefix(&self.scope).is_some_and(|rest| rest.starts_with('/'))
    }

    /// Nothing to send: not offered nor saved.
    pub fn is_blank(&self) -> bool {
        self.command.trim().is_empty()
    }

    /// Dangerous by its words or marked by the user.
    pub fn needs_confirm(&self) -> bool {
        self.confirm || !crate::multi_run::danger_words(&self.command).is_empty()
    }
}

/// A command added in the settings starts empty and is saved with each
/// keystroke; until it has a line to send it stays out of the file.
fn without_blank_commands<S: serde::Serializer>(
    commands: &[SavedCommand],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(commands.iter().filter(|command| !command.is_blank()))
}

/// "Credenciais padrão do grupo": the SSH login a connection that inherits
/// gets a copy of. The SSH and VNC passwords live in the vault under
/// `vault_id`, read when a connection opens.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupCredential {
    /// Stable key of the vault entries, so renaming the group keeps them.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(default)]
    pub user: String,
    #[serde(default)]
    pub auth: CredentialAuth,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_file: Option<PathBuf>,
    /// As `SshSettings::jump`: a connection id, a typed address or empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub jump: String,
    /// Forwards of every connection in the group and its subgroups, inherit
    /// or not, besides the connection's own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forwards: Vec<Forward>,
    /// "Chave de host nova" of the group and its subgroups, over the
    /// preference, so a catalog handed to a team comes with it.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient_host_keys")]
    pub host_keys: Option<HostKeys>,
}

/// The value is typed by hand in the file: one this version does not know
/// leaves the group on the preference instead of failing the whole catalog.
fn lenient_host_keys<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<HostKeys>, D::Error> {
    let value = toml::Value::deserialize(deserializer)?;
    match value.try_into() {
        Ok(host_keys) => Ok(Some(host_keys)),
        Err(error) => {
            log::warn!("folder_credential.host_keys: {error}");
            Ok(None)
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CredentialAuth {
    #[default]
    Password,
    Key,
    Agent,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Connection {
    /// Stable key of the vault entries; never shown.
    pub id: String,
    pub name: String,
    pub host: String,
    /// Empty for the root.
    #[serde(default)]
    pub folder: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub services: Services,
    #[serde(default)]
    pub vnc: VncSettings,
    #[serde(default)]
    pub ssh: SshSettings,
    #[serde(default, skip_serializing_if = "is_false")]
    pub favorite: bool,
    /// Unix seconds of the last time it was opened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used: Option<u64>,
    /// Free text shown in the editor, as "scale on ttyS1".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    /// Follows the credentials of its groups: the SSH login is a copy of
    /// the nearest one, and the passwords it lacks come from the vault of
    /// the groups.
    #[serde(default, skip_serializing_if = "is_false")]
    pub inherit: bool,
    /// Vault ids of the group credentials it inherits, nearest first; kept
    /// by `Catalog::sync_inherited`, never saved.
    #[serde(skip)]
    pub inherited_vaults: Vec<String>,
    /// The forwards of its groups, nearest first; kept by
    /// `Catalog::sync_inherited`, never saved.
    #[serde(skip)]
    pub group_forwards: Vec<Forward>,
    /// "Chave de host nova" of the nearest group that sets it; kept by
    /// `Catalog::sync_inherited`, never saved.
    #[serde(skip)]
    pub group_host_keys: Option<HostKeys>,
    /// Folder the SFTP tree opens in instead of the home folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sftp_start: Option<SftpStart>,
}

/// Where the SFTP tree of a session opens, and how it is sorted there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SftpStart {
    pub dir: String,
    #[serde(default)]
    pub sort: crate::sftp::Sort,
    #[serde(default = "ascending")]
    pub ascending: bool,
}

fn ascending() -> bool {
    true
}

fn is_false(value: &bool) -> bool {
    !value
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Services {
    pub sftp: bool,
    pub vnc: bool,
    pub ssh: bool,
}

impl Default for Services {
    fn default() -> Self {
        Self { sftp: false, vnc: true, ssh: false }
    }
}

impl Services {
    /// What a connection made in the editor starts with, as the mockup.
    pub const ALL: Services = Services { sftp: true, vnc: true, ssh: true };

    /// SFTP and the terminal share one SSH login.
    pub fn uses_ssh_login(self) -> bool {
        self.sftp || self.ssh
    }

    pub fn any(self) -> bool {
        self.sftp || self.vnc || self.ssh
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VncSettings {
    pub port: u16,
    /// Only applies when the connection has an SSH login.
    pub tunnel: bool,
    /// Login for servers that ask for one, such as RealVNC with system
    /// authentication over RSA-AES or UltraVNC with MS-Logon II; empty
    /// sends only the password.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub user: String,
    /// PEM file with the CA that signs the server certificate, for the
    /// VeNCrypt X509 subtypes; empty uses only the subtypes that do not
    /// check the server.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ca_file: String,
    /// Opens the session in "Só ver" (`Some(true)`) or with control
    /// (`Some(false)`); `None` follows the group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view_only: Option<bool>,
}

impl Default for VncSettings {
    fn default() -> Self {
        Self {
            port: DEFAULT_VNC_PORT,
            tunnel: true,
            user: String::new(),
            ca_file: String::new(),
            view_only: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SshSettings {
    pub port: u16,
    #[serde(default)]
    pub user: String,
    /// Relative paths are taken from the SSH keys folder of the preferences.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_file: Option<PathBuf>,
    /// The jump host (ProxyJump): the id of a catalog connection with SSH,
    /// or a typed `user@host:port`. Empty for a direct connection.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub jump: String,
    /// Port forwards of every session of this connection.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forwards: Vec<Forward>,
}

impl Default for SshSettings {
    fn default() -> Self {
        Self {
            port: DEFAULT_SSH_PORT,
            user: String::new(),
            key_file: None,
            jump: String::new(),
            forwards: Vec::new(),
        }
    }
}

/// One `-L` or `-R` forward kept with the connection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Forward {
    /// `true` for `-R`: the port listens on the server.
    #[serde(default)]
    pub remote: bool,
    pub listen: u16,
    pub host: String,
    pub port: u16,
    /// Starts when the session connects; otherwise from the Ports dialog.
    #[serde(default)]
    pub auto: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

impl Connection {
    pub fn new() -> Self {
        Self {
            id: new_id(),
            name: String::new(),
            host: String::new(),
            folder: String::new(),
            tags: Vec::new(),
            services: Services::default(),
            vnc: VncSettings::default(),
            ssh: SshSettings::default(),
            favorite: false,
            last_used: None,
            notes: String::new(),
            inherit: false,
            inherited_vaults: Vec::new(),
            group_host_keys: None,
            group_forwards: Vec::new(),
            sftp_start: None,
        }
    }

    /// Its own forwards, then those of its groups; a group's forward on a
    /// port the connection already listens on gives way to its own.
    pub fn forwards(&self) -> Vec<Forward> {
        let mut forwards = self.ssh.forwards.clone();
        for forward in &self.group_forwards {
            if !forwards.iter().any(|taken| taken.remote == forward.remote && taken.listen == forward.listen)
            {
                forwards.push(forward.clone());
            }
        }
        forwards
    }

    pub fn tunnels_vnc(&self) -> bool {
        self.services.vnc && self.vnc.tunnel && self.services.uses_ssh_login()
    }

    /// Every word of the query must appear in the name, host, folder or a
    /// tag, ignoring case: "117 301" finds "Estação 301" in "Filial 117"; "#ops"
    /// looks only at the tags.
    pub fn matches(&self, query: &str) -> bool {
        let haystack =
            format!("{}\n{}\n{}\n{}", self.name, self.host, self.folder, self.tags.join("\n")).to_lowercase();
        query.split_whitespace().all(|word| match word.strip_prefix('#') {
            Some(tag) if !tag.is_empty() => {
                let tag = tag.to_lowercase();
                self.tags.iter().any(|known| known.to_lowercase().contains(&tag))
            }
            _ => haystack.contains(&word.to_lowercase()),
        })
    }

    pub fn in_folder(&self, folder: &str) -> bool {
        is_within(&self.folder, folder)
    }
}

/// The credential of `folder` or of its nearest parent in `credentials`.
pub fn group_credential<'a>(
    credentials: &'a BTreeMap<String, GroupCredential>,
    folder: &str,
) -> Option<(&'a str, &'a GroupCredential)> {
    group_credentials(credentials, folder).into_iter().next()
}

/// The nearest credential of `folder` that gives an SSH login, the one an
/// inheriting connection copies.
pub fn inherited_login<'a>(
    credentials: &'a BTreeMap<String, GroupCredential>,
    folder: &str,
) -> Option<(&'a str, &'a GroupCredential)> {
    group_credentials(credentials, folder).into_iter().find(|(_, credential)| credential.has_login())
}

/// The credentials of `folder` and of its parents, nearest first.
pub fn group_credentials<'a>(
    credentials: &'a BTreeMap<String, GroupCredential>,
    folder: &str,
) -> Vec<(&'a str, &'a GroupCredential)> {
    ancestors(folder)
        .filter_map(|path| credentials.get_key_value(path))
        .map(|(group, credential)| (group.as_str(), credential))
        .collect()
}

impl GroupCredential {
    /// Key of its passwords in the vault, apart from the connection ids.
    pub fn vault_id(&self) -> String {
        format!("group-{}", self.id)
    }

    /// The group gives an SSH login, not only a VNC password.
    pub fn has_login(&self) -> bool {
        !self.user.is_empty()
    }

    /// Writes the login into `connection`; a jump to itself is dropped. A
    /// credential without user leaves the SSH login of the connection.
    pub fn apply(&self, connection: &mut Connection) {
        if !self.has_login() {
            return;
        }
        connection.ssh.user = self.user.clone();
        connection.ssh.key_file = match self.auth {
            CredentialAuth::Key => self.key_file.clone(),
            CredentialAuth::Password | CredentialAuth::Agent => None,
        };
        connection.ssh.jump = if self.jump == connection.id { String::new() } else { self.jump.clone() };
    }
}

/// `folder` and its parents, nearest first. A team file ends at its root,
/// the empty path, whose settings are those of the published group; in the
/// app catalog a team ends at `@id`. `Catalog::import` keeps settings of
/// the empty path out of the personal catalog, where they would hold for
/// every group without a way to change them.
fn ancestors(folder: &str) -> impl Iterator<Item = &str> {
    let root = (!folder.is_empty() && !folder.starts_with('@')).then_some("");
    std::iter::successors(Some(folder), |path| path.rsplit_once(FOLDER_SEPARATOR).map(|(parent, _)| parent))
        .chain(root)
}

/// Field by field, down into the SSH and VNC settings: what `mine` changed
/// since `base`, the rest from `theirs`. Two windows that changed different
/// fields of one connection keep both changes.
pub fn merge_connection(base: &Connection, mine: &Connection, theirs: &Connection) -> Connection {
    let value = |connection: &Connection| toml::Value::try_from(connection).ok();
    let (Some(base), Some(mine), Some(their_value)) = (value(base), value(mine), value(theirs)) else {
        return theirs.clone();
    };
    merge_value(Some(&base), Some(&mine), Some(&their_value))
        .and_then(|merged| merged.try_into().ok())
        .unwrap_or_else(|| theirs.clone())
}

fn merge_value(
    base: Option<&toml::Value>,
    mine: Option<&toml::Value>,
    theirs: Option<&toml::Value>,
) -> Option<toml::Value> {
    if mine == base {
        return theirs.cloned();
    }
    match (base, mine, theirs) {
        (
            Some(toml::Value::Table(base)),
            Some(toml::Value::Table(mine)),
            Some(toml::Value::Table(theirs)),
        ) => {
            let keys: BTreeSet<&String> = base.keys().chain(mine.keys()).chain(theirs.keys()).collect();
            let table = keys
                .into_iter()
                .filter_map(|key| {
                    merge_value(base.get(key), mine.get(key), theirs.get(key))
                        .map(|value| (key.clone(), value))
                })
                .collect();
            Some(toml::Value::Table(table))
        }
        _ => mine.cloned(),
    }
}

/// `folder` is `parent` or below it; the empty parent holds everything.
pub fn is_within(folder: &str, parent: &str) -> bool {
    parent.is_empty()
        || folder == parent
        || folder.strip_prefix(parent).is_some_and(|rest| rest.starts_with(FOLDER_SEPARATOR))
}

/// Unique enough for one catalog: creation time in nanoseconds plus a
/// process counter, so two connections made in the same instant differ.
pub fn new_id() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|time| time.as_nanos()).unwrap_or_default();
    format!("{nanos:x}-{:x}", COUNTER.fetch_add(1, Ordering::Relaxed))
}

/// What `Catalog::import` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Imported {
    /// Connections in the file.
    pub count: usize,
    /// Of those, the ones that replaced a different version here.
    pub replaced: usize,
}

/// Trims a folder path typed by the user: no empty levels, no spaces
/// around the separators.
pub fn clean_folder(folder: &str) -> String {
    folder
        .split(FOLDER_SEPARATOR)
        .map(str::trim)
        .filter(|level| !level.is_empty())
        .collect::<Vec<_>>()
        .join(&FOLDER_SEPARATOR.to_string())
}

/// Splits tags typed as "ops, web desktop" into ["ops", "web desktop"].
pub fn parse_tags(text: &str) -> Vec<String> {
    let mut tags: Vec<String> = Vec::new();
    for tag in text.split(',').map(str::trim).filter(|tag| !tag.is_empty()) {
        if !tags.iter().any(|known| known == tag) {
            tags.push(tag.to_string());
        }
    }
    tags
}

/// The part of a catalog file read before the rest, to refuse a file of a
/// later Trinect with a clear reason rather than a field it cannot parse.
#[derive(Deserialize)]
struct Header {
    #[serde(default)]
    format: u32,
}

impl Catalog {
    pub fn from_toml(text: &str) -> Result<Self, String> {
        let header: Header = toml::from_str(text).map_err(|error| error.to_string())?;
        if header.format > FORMAT {
            return Err(crate::i18n::t!("catalog-newer-format", format = header.format));
        }
        let mut catalog: Catalog = toml::from_str(text).map_err(|error| error.to_string())?;
        catalog.normalize();
        Ok(catalog)
    }

    pub fn to_toml(&self) -> String {
        let body = toml::to_string_pretty(self).expect("the catalog always serializes");
        format!("format = {FORMAT}\n\n{body}")
    }

    /// A missing file is an empty catalog.
    pub fn load(path: &Path) -> Result<Self, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::from_toml(&text).map_err(|error| format!("{}: {error}", path.display())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(format!("{}: {error}", path.display())),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        write_atomically(path, &self.to_toml())
    }

    /// Adds the imported connections. One with an id already here, or else
    /// one that was here before with the same host and ports in the same
    /// group, takes the file's version and is counted so the user is told;
    /// favorite and last use stay of this person. Group colors, group
    /// credentials and SFTP folders come where this catalog has none of
    /// its own; a personal saved command of the same name takes the file's
    /// version. Groups of a team stay with the team.
    pub fn import(&mut self, other: Catalog) -> Imported {
        let personal = |folder: &str| crate::team::team_id(folder).is_none();
        let connections: Vec<Connection> =
            other.connections.into_iter().filter(|connection| personal(&connection.folder)).collect();
        let mut imported = Imported { count: connections.len(), replaced: 0 };
        self.folders.extend(other.folders.into_iter().filter(|folder| personal(folder)));
        for (folder, color) in other.folder_colors.into_iter().filter(|(folder, _)| personal(folder)) {
            self.folder_colors.entry(folder).or_insert(color);
        }
        for (folder, credential) in
            other.folder_credentials.into_iter().filter(|(folder, _)| !folder.is_empty() && personal(folder))
        {
            self.folder_credentials.entry(folder).or_insert(credential);
        }
        for (folder, start) in
            other.folder_sftp.into_iter().filter(|(folder, _)| !folder.is_empty() && personal(folder))
        {
            self.folder_sftp.entry(folder).or_insert(start);
        }
        for command in other.commands.into_iter().filter(|command| personal(&command.scope)) {
            let same = |current: &SavedCommand| personal(&current.scope) && current.name == command.name;
            match self.commands.iter_mut().find(|current| same(current)) {
                Some(current) => *current = command,
                None => self.commands.push(command),
            }
        }
        // The host match looks only at what was here before the import and
        // was not matched yet: two machines of the file on one host (two
        // containers, say) would otherwise end as one.
        let before = self.connections.len();
        let mut matched = std::collections::HashSet::new();
        for mut connection in connections {
            let by_id = self
                .connections
                .iter()
                .position(|current| personal(&current.folder) && current.id == connection.id);
            let same_machine = |current: &Connection| {
                personal(&current.folder)
                    && !matched.contains(&current.id)
                    && !connection.host.trim().is_empty()
                    && current.host.trim().eq_ignore_ascii_case(connection.host.trim())
                    && (current.ssh.port, current.vnc.port) == (connection.ssh.port, connection.vnc.port)
                    && clean_folder(&current.folder) == clean_folder(&connection.folder)
            };
            let found = by_id.or_else(|| self.connections[..before].iter().position(same_machine));
            match found.map(|index| &mut self.connections[index]) {
                Some(current) => {
                    matched.insert(current.id.clone());
                    connection.id = current.id.clone();
                    connection.favorite = current.favorite;
                    connection.last_used = current.last_used;
                    imported.replaced += usize::from(*current != connection);
                    *current = connection;
                }
                None => {
                    connection.favorite = false;
                    connection.last_used = None;
                    if self.connections.iter().any(|current| current.id == connection.id) {
                        connection.id = new_id();
                    }
                    self.connections.push(connection);
                }
            }
        }
        self.normalize();
        imported
    }

    /// Three-way merge by connection id, group, saved command and team id:
    /// whatever `mine` changed since `base` wins, the rest comes from
    /// `theirs`.
    pub fn rebase(base: &Catalog, mine: &Catalog, theirs: &Catalog) -> Catalog {
        fn pick<'a, T: PartialEq>(
            base: Option<&'a T>,
            mine: Option<&'a T>,
            theirs: Option<&'a T>,
        ) -> Option<&'a T> {
            if mine == base { theirs } else { mine }
        }
        fn by_group<V: Clone + PartialEq>(
            base: &BTreeMap<String, V>,
            mine: &BTreeMap<String, V>,
            theirs: &BTreeMap<String, V>,
        ) -> BTreeMap<String, V> {
            mine.keys()
                .chain(theirs.keys())
                .filter_map(|key| {
                    let chosen = pick(base.get(key), mine.get(key), theirs.get(key));
                    chosen.map(|value| (key.clone(), value.clone()))
                })
                .collect()
        }
        fn by_id<T: Clone + PartialEq>(base: &[T], mine: &[T], theirs: &[T], id: fn(&T) -> &str) -> Vec<T> {
            fn find<'a, T>(list: &'a [T], key: &str, id: fn(&T) -> &str) -> Option<&'a T> {
                list.iter().find(|item| id(item) == key)
            }
            let find = |list, key| find(list, key, id);
            let mut keys: Vec<&str> = theirs.iter().map(id).collect();
            keys.extend(mine.iter().map(id).filter(|key| find(theirs, key).is_none()));
            keys.into_iter()
                .filter_map(|key| pick(find(base, key), find(mine, key), find(theirs, key)).cloned())
                .collect()
        }
        // For lists without an id, an edit is a removal and an addition.
        fn by_item<T: Clone + PartialEq>(base: &[T], mine: &[T], theirs: &[T]) -> Vec<T> {
            let kept = |item: &T| {
                if mine.contains(item) == base.contains(item) {
                    theirs.contains(item)
                } else {
                    mine.contains(item)
                }
            };
            let added = theirs.iter().filter(|item| !mine.contains(item));
            mine.iter().chain(added).filter(|item| kept(item)).cloned().collect()
        }
        let mut merged = Catalog {
            folders: by_item(&base.folders, &mine.folders, &theirs.folders),
            folder_colors: by_group(&base.folder_colors, &mine.folder_colors, &theirs.folder_colors),
            folder_credentials: by_group(
                &base.folder_credentials,
                &mine.folder_credentials,
                &theirs.folder_credentials,
            ),
            folder_sftp: by_group(&base.folder_sftp, &mine.folder_sftp, &theirs.folder_sftp),
            view_only_folders: {
                let list = |set: &BTreeSet<String>| set.iter().cloned().collect::<Vec<_>>();
                let (base, mine, theirs) = (
                    list(&base.view_only_folders),
                    list(&mine.view_only_folders),
                    list(&theirs.view_only_folders),
                );
                by_item(&base, &mine, &theirs).into_iter().collect()
            },
            connections: by_id(&base.connections, &mine.connections, &theirs.connections, |c| &c.id)
                .into_iter()
                .map(|chosen| {
                    fn find<'a>(list: &'a [Connection], id: &str) -> Option<&'a Connection> {
                        list.iter().find(|c| c.id == id)
                    }
                    let id = chosen.id.as_str();
                    match (
                        find(&base.connections, id),
                        find(&mine.connections, id),
                        find(&theirs.connections, id),
                    ) {
                        (Some(base), Some(mine), Some(theirs)) => merge_connection(base, mine, theirs),
                        _ => chosen,
                    }
                })
                .collect(),
            commands: by_item(&base.commands, &mine.commands, &theirs.commands),
            teams: by_id(&base.teams, &mine.teams, &theirs.teams, |team| &team.id),
            publish: by_group(&base.publish, &mine.publish, &theirs.publish),
        };
        merged.normalize();
        merged
    }

    /// Every folder and its parents listed once, sorted.
    pub fn normalize(&mut self) {
        for connection in &mut self.connections {
            connection.folder = clean_folder(&connection.folder);
        }
        let mut folders: Vec<String> = self
            .folders
            .iter()
            .map(|folder| clean_folder(folder))
            .chain(self.connections.iter().map(|connection| connection.folder.clone()))
            .filter(|folder| !folder.is_empty())
            .collect();
        // `@id` alone is the team head of the sidebar, not a group.
        let parents: Vec<String> = folders
            .iter()
            .flat_map(|folder| {
                folder
                    .match_indices(FOLDER_SEPARATOR)
                    .map(|(index, _)| folder[..index].to_string())
                    .filter(|parent| !parent.starts_with('@') || parent.contains(FOLDER_SEPARATOR))
                    .collect::<Vec<_>>()
            })
            .collect();
        folders.extend(parents);
        folders.sort_by_key(|folder| folder.to_lowercase());
        folders.dedup();
        self.folders = folders;
        // The root of a team file, and `@id` of a team in the app catalog,
        // hold the credential of the published group without being groups.
        let root = |folder: &str| {
            !folder.contains(FOLDER_SEPARATOR) && (folder.is_empty() || folder.starts_with('@'))
        };
        self.folder_credentials.retain(|folder, _| root(folder) || self.folders.contains(folder));
        self.sync_inherited();
    }

    /// Sets or, with `None`, removes the credential of `group`, which keeps
    /// the vault id it had; returns the connections that inherit it now.
    pub fn set_group_credential(&mut self, group: &str, credential: Option<GroupCredential>) -> Vec<String> {
        match credential {
            Some(mut credential) => {
                credential.id = match self.folder_credentials.get(group) {
                    Some(saved) if !saved.id.is_empty() => saved.id.clone(),
                    _ if credential.id.is_empty() => new_id(),
                    _ => credential.id,
                };
                self.folder_credentials.insert(group.to_string(), credential)
            }
            None => self.folder_credentials.remove(group),
        };
        self.sync_inherited();
        self.connections
            .iter()
            .filter(|connection| !connection.inherited_vaults.is_empty() && connection.in_folder(group))
            .map(|connection| connection.id.clone())
            .collect()
    }

    /// Copies each group credential into the connections that inherit it
    /// and lists the vaults they read. One whose groups have none keeps
    /// its login and gets the credential its group receives later.
    pub fn sync_inherited(&mut self) {
        for connection in &mut self.connections {
            connection.inherited_vaults.clear();
            let found: Vec<&GroupCredential> =
                group_credentials(&self.folder_credentials, &connection.folder)
                    .into_iter()
                    .map(|(_, found)| found)
                    .collect();
            connection.group_forwards =
                found.iter().flat_map(|credential| credential.forwards.iter().cloned()).collect();
            connection.group_host_keys = found.iter().find_map(|credential| credential.host_keys);
            if !connection.inherit {
                continue;
            }
            if let Some(nearest) = found.iter().find(|credential| credential.has_login()) {
                nearest.apply(connection);
            }
            connection.inherited_vaults =
                found.iter().filter(|credential| !credential.id.is_empty()).map(|c| c.vault_id()).collect();
        }
    }

    /// Makes the connections follow the credentials of their groups, as
    /// "Usar credenciais do grupo" of the selection; returns how many
    /// changed.
    pub fn inherit_group_credentials(&mut self, ids: &[String]) -> usize {
        let mut changed = 0;
        for connection in &mut self.connections {
            if ids.contains(&connection.id) && !connection.inherit {
                connection.inherit = true;
                changed += 1;
            }
        }
        self.sync_inherited();
        changed
    }

    /// The team a group or connection folder belongs to.
    pub fn team_of(&self, folder: &str) -> Option<&crate::team::Source> {
        let id = crate::team::team_id(folder)?;
        self.teams.iter().find(|team| team.id == id)
    }

    /// `folderLabel` of the mockup: `Filial Norte / Estações`, or for a team
    /// group `Suporte N2 / Filial Norte`, with the team name for `@id`.
    pub fn folder_label(&self, folder: &str) -> String {
        match self.team_of(folder) {
            Some(team) => std::iter::once(team.name.as_str())
                .chain(
                    crate::team::inner_folder(folder).split(FOLDER_SEPARATOR).filter(|part| !part.is_empty()),
                )
                .collect::<Vec<_>>()
                .join(" / "),
            None => folder.replace(FOLDER_SEPARATOR, " / "),
        }
    }

    /// A group of a team catalog: its structure is of whoever publishes it.
    pub fn read_only(&self, folder: &str) -> bool {
        self.team_of(folder).is_some()
    }

    /// The catalog of this person alone, as `catalog.toml` keeps it.
    pub fn personal(&self) -> Catalog {
        let mut personal = self.clone();
        for team in &self.teams {
            crate::team::detach(&mut personal, &team.id);
        }
        personal
    }

    /// The catalog "Exportar catálogo" writes: the personal one, without
    /// where its groups are published for a team, which is of this person.
    pub fn exported(&self) -> Catalog {
        Catalog { publish: BTreeMap::new(), ..self.personal() }
    }

    /// `folder` or one of its parents opens its sessions in "Só ver".
    pub fn folder_view_only(&self, folder: &str) -> bool {
        self.view_only_folders.iter().any(|group| is_within(folder, group))
    }

    /// A session of `connection` opens in "Só ver": by its own choice or,
    /// without one, by that of its groups.
    pub fn opens_view_only(&self, connection: &Connection) -> bool {
        connection.vnc.view_only.unwrap_or_else(|| self.folder_view_only(&connection.folder))
    }

    /// Where the SFTP tree of `connection` opens: its own folder or,
    /// without one, that of its nearest group.
    pub fn sftp_start<'a>(&'a self, connection: &'a Connection) -> Option<&'a SftpStart> {
        connection
            .sftp_start
            .as_ref()
            .or_else(|| ancestors(&connection.folder).find_map(|path| self.folder_sftp.get(path)))
    }

    pub fn get(&self, id: &str) -> Option<&Connection> {
        self.connections.iter().find(|connection| connection.id == id)
    }

    /// Inserts or replaces by id.
    pub fn upsert(&mut self, connection: Connection) {
        match self.connections.iter_mut().find(|current| current.id == connection.id) {
            Some(current) => *current = connection,
            None => self.connections.push(connection),
        }
        self.normalize();
    }

    /// Renames or moves a group with its subgroups, connections and colors.
    pub fn rename_folder(&mut self, path: &str, destination: &str) {
        let rename = |folder: &str| -> String {
            match folder.strip_prefix(path) {
                Some(rest) if rest.is_empty() || rest.starts_with(FOLDER_SEPARATOR) => {
                    format!("{destination}{rest}")
                }
                _ => folder.to_string(),
            }
        };
        self.folders = self.folders.iter().map(|folder| rename(folder)).collect();
        for connection in &mut self.connections {
            connection.folder = rename(&connection.folder);
        }
        self.folder_colors = std::mem::take(&mut self.folder_colors)
            .into_iter()
            .map(|(folder, color)| (rename(&folder), color))
            .collect();
        self.folder_credentials = std::mem::take(&mut self.folder_credentials)
            .into_iter()
            .map(|(folder, credential)| (rename(&folder), credential))
            .collect();
        self.folder_sftp = std::mem::take(&mut self.folder_sftp)
            .into_iter()
            .map(|(folder, start)| (rename(&folder), start))
            .collect();
        self.publish = std::mem::take(&mut self.publish)
            .into_iter()
            .map(|(folder, publish)| (rename(&folder), publish))
            .collect();
        self.view_only_folders =
            std::mem::take(&mut self.view_only_folders).iter().map(|folder| rename(folder)).collect();
        self.normalize();
    }

    pub fn remove(&mut self, id: &str) {
        self.connections.retain(|connection| connection.id != id);
    }

    /// Removes a group and its subgroups. Their connections go to
    /// `destination` (empty for no group), and so does the scope of the
    /// saved commands kept for them. Returns how many connections moved.
    pub fn delete_folder(&mut self, folder: &str, destination: &str) -> usize {
        if folder.is_empty() || is_within(destination, folder) && !destination.is_empty() {
            return 0;
        }
        let mut moved = 0;
        for connection in &mut self.connections {
            if is_within(&connection.folder, folder) {
                connection.folder = destination.to_string();
                moved += 1;
            }
        }
        for command in &mut self.commands {
            if !command.scope.is_empty() && is_within(&command.scope, folder) {
                command.scope = destination.to_string();
            }
        }
        self.folders.retain(|current| !is_within(current, folder));
        self.folder_colors.retain(|current, _| !is_within(current, folder));
        self.folder_credentials.retain(|current, _| !is_within(current, folder));
        self.folder_sftp.retain(|current, _| !is_within(current, folder));
        self.publish.retain(|current, _| !is_within(current, folder));
        self.view_only_folders.retain(|current| !is_within(current, folder));
        self.normalize();
        moved
    }
}

/// The path typed in a file field, with a leading `~` for the home folder,
/// as a shell reads it; without this `~/backup.toml` would become a folder
/// named `~` in the working folder.
pub fn expand_home(path: &str) -> PathBuf {
    let path = path.trim();
    match (path.strip_prefix('~'), std::env::home_dir()) {
        (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with(['/', std::path::MAIN_SEPARATOR]) => {
            home.join(rest.trim_start_matches(['/', std::path::MAIN_SEPARATOR]))
        }
        _ => PathBuf::from(path),
    }
}

/// `file` in `dir`, or the first of `name-2.ext`, `name-3.ext`… not taken,
/// so a second export does not land on the first.
pub fn free_path(dir: &Path, file: &str) -> PathBuf {
    let (stem, extension) = file.rsplit_once('.').map_or((file, ""), |(stem, ext)| (stem, ext));
    std::iter::once(dir.join(file))
        .chain((2..).map(|n| {
            let name =
                if extension.is_empty() { format!("{stem}-{n}") } else { format!("{stem}-{n}.{extension}") };
            dir.join(name)
        }))
        .find(|path| !path.exists())
        .expect("some name is free")
}

/// Creates the folder when missing and writes the file with `replace_file`.
pub fn write_atomically(path: &Path, text: &str) -> Result<(), String> {
    std::fs::create_dir_all(folder_of(path)).map_err(|error| format!("{}: {error}", path.display()))?;
    replace_file(path, text)
}

fn folder_of(path: &Path) -> &Path {
    path.parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or(Path::new("."))
}

/// Writes through a temporary file in the same folder, which must exist,
/// so a crash or a power cut leaves the old file whole or the new one whole.
pub fn replace_file(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);

    let describe = |error: std::io::Error| format!("{}: {error}", path.display());
    // One per process and per write: two Trinect windows, or two threads
    // of one, saving at once must not swap each other's half-written file.
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let serial = NEXT.fetch_add(1, Ordering::Relaxed);
    let temporary = path.with_file_name(format!("{name}.{}-{serial}.tmp", std::process::id()));
    // Without `sync_all` some file systems (XFS, NTFS) may put the rename
    // on disk before the data, leaving an empty file after a power cut.
    let written = std::fs::File::create(&temporary).and_then(|mut file| {
        file.write_all(text.as_bytes())?;
        file.sync_all()
    });
    if let Err(error) = written.and_then(|()| std::fs::rename(&temporary, path)) {
        // The temporary is litter once the write failed; the error that
        // counts is the write's.
        let _ = std::fs::remove_file(&temporary);
        return Err(describe(error));
    }
    // On Unix the rename is an entry of the folder, on disk once the
    // folder is flushed.
    #[cfg(unix)]
    std::fs::File::open(folder_of(path)).and_then(|folder| folder.sync_all()).map_err(describe)?;
    Ok(())
}

/// A file the app reads whole at startup and writes back whole.
pub trait Stored: Clone + Default {
    /// A missing file is the default value.
    fn load(path: &Path) -> Result<Self, String>;
    fn save(&self, path: &Path) -> Result<(), String>;
    /// Three-way merge for a file another window wrote since this one read
    /// it: what `mine` changed since `base` wins, the rest is `theirs`.
    fn rebase(base: &Self, mine: &Self, theirs: &Self) -> Self;
}

impl Stored for Catalog {
    fn load(path: &Path) -> Result<Self, String> {
        Catalog::load(path)
    }

    fn save(&self, path: &Path) -> Result<(), String> {
        Catalog::save(self, path)
    }

    fn rebase(base: &Self, mine: &Self, theirs: &Self) -> Self {
        Catalog::rebase(base, mine, theirs)
    }
}

/// What a save did besides writing.
#[derive(Debug)]
pub struct Saved<T> {
    /// Another Trinect window wrote the file since this one read it: both
    /// sides merged, which is what was written and what the app shows now.
    pub merged: Option<T>,
    /// The file there had not loaded and was copied here first.
    pub kept: Option<PathBuf>,
}

/// When and how big a file was, to tell whether someone else wrote it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
}

fn stamp(path: &Path) -> Option<Stamp> {
    let metadata = std::fs::metadata(path).ok()?;
    Some(Stamp { modified: metadata.modified().ok(), len: metadata.len() })
}

/// `catalog.toml` or `preferences.toml` as this process last read or wrote
/// it. Each window keeps the whole file in memory, so a save checks first
/// whether another one wrote it in between.
#[derive(Debug)]
pub struct Store<T> {
    path: PathBuf,
    /// What the file held then, the base of the merge.
    base: T,
    stamp: Option<Stamp>,
    /// The file did not load (bad syntax, a value of a later version, no
    /// permission): the app runs on the defaults, and the first save copies
    /// the file aside so those defaults never replace it unseen.
    unreadable: bool,
}

impl<T: Stored> Store<T> {
    /// Reads the file; when it does not load, the value is the default and
    /// the error says why.
    pub fn open(path: PathBuf) -> (Self, T, Option<String>) {
        match Self::read(path.clone(), T::load) {
            Ok((store, value)) => (store, value, None),
            Err(error) => {
                let store = Self { stamp: stamp(&path), path, base: T::default(), unreadable: true };
                (store, T::default(), Some(error))
            }
        }
    }

    /// Reads the file with `load`, which may fill in a missing file; no
    /// store when it does not load.
    pub fn read(path: PathBuf, load: impl FnOnce(&Path) -> Result<T, String>) -> Result<(Self, T), String> {
        // Taken first: a write by another window during the read shows up
        // as a change at the next save instead of being missed.
        let stamp = stamp(&path);
        let value = load(&path)?;
        Ok((Self { path, base: value.clone(), stamp, unreadable: false }, value))
    }

    pub fn save(&mut self, mine: &T) -> Result<Saved<T>, String> {
        let mut saved = Saved { merged: None, kept: None };
        // A file gone since is not read as everything deleted: `mine` is
        // written back.
        if let Some(now) = stamp(&self.path)
            && !self.unreadable
            && Some(now) != self.stamp
        {
            match T::load(&self.path) {
                Ok(theirs) => saved.merged = Some(T::rebase(&self.base, mine, &theirs)),
                Err(_) => self.unreadable = true,
            }
        }
        if self.unreadable {
            // Nothing is written while the copy fails: the file stays as it is.
            saved.kept = keep_aside(&self.path)?;
            self.unreadable = false;
        }
        let written = saved.merged.as_ref().unwrap_or(mine);
        written.save(&self.path)?;
        self.base = written.clone();
        self.stamp = stamp(&self.path);
        Ok(saved)
    }
}

/// Copies `path` to `<name>.unreadable-<unix seconds>` beside it; `None`
/// when there is no file.
fn keep_aside(path: &Path) -> Result<Option<PathBuf>, String> {
    if !path.exists() {
        return Ok(None);
    }
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let kept = path.with_file_name(format!("{name}.unreadable-{seconds}"));
    std::fs::copy(path, &kept).map_err(|error| format!("{}: {error}", kept.display()))?;
    Ok(Some(kept))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_paths_read_the_home_folder() {
        let home = std::env::home_dir().unwrap();
        assert_eq!(expand_home("~/backup.toml"), home.join("backup.toml"));
        assert_eq!(expand_home(" ~ "), home);
        assert_eq!(expand_home("~outro/a.toml"), PathBuf::from("~outro/a.toml"));
        assert_eq!(expand_home("pasta/a.toml"), PathBuf::from("pasta/a.toml"));
    }

    #[test]
    fn a_second_export_gets_a_free_name() {
        let dir = std::env::temp_dir().join(format!("trinect-free-path-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(free_path(&dir, "catalogo.toml"), dir.join("catalogo.toml"));
        std::fs::write(dir.join("catalogo.toml"), "").unwrap();
        assert_eq!(free_path(&dir, "catalogo.toml"), dir.join("catalogo-2.toml"));
        std::fs::write(dir.join("catalogo-2.toml"), "").unwrap();
        assert_eq!(free_path(&dir, "catalogo.toml"), dir.join("catalogo-3.toml"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn machine(name: &str, folder: &str, tags: &[&str]) -> Connection {
        Connection {
            name: name.into(),
            host: "192.0.2.10".into(),
            folder: folder.into(),
            tags: tags.iter().map(|tag| tag.to_string()).collect(),
            services: Services { sftp: true, vnc: true, ssh: true },
            ssh: SshSettings {
                user: "root".into(),
                key_file: Some("id_ed25519".into()),
                ..Default::default()
            },
            ..Connection::new()
        }
    }

    #[test]
    fn toml_round_trip_keeps_everything_and_no_secret() {
        let mut catalog = Catalog {
            folder_credentials: BTreeMap::new(),
            folder_sftp: BTreeMap::new(),
            view_only_folders: BTreeSet::new(),
            commands: vec![],
            teams: vec![],
            publish: BTreeMap::new(),
            folders: vec!["Vazia".into()],
            folder_colors: BTreeMap::from([("Filiais".into(), "#3b82f6".into())]),
            connections: vec![
                Connection {
                    favorite: true,
                    last_used: Some(1_764_500_000),
                    ..machine("Estação 301", "Filiais/Filial 117", &["ops", "desktop"])
                },
                Connection { name: "Servidor".into(), host: "srv".into(), ..Connection::new() },
            ],
        };
        catalog.normalize();
        let text = catalog.to_toml();
        assert_eq!(Catalog::from_toml(&text).unwrap(), catalog);
        assert_eq!(catalog.folders, ["Filiais", "Filiais/Filial 117", "Vazia"]);
        assert!(!text.to_lowercase().contains("password") && !text.contains("senha"));
        assert!(text.contains("favorite = true") && text.contains("[folder_colors]"));
    }

    #[test]
    fn old_files_without_the_new_fields_still_load() {
        let old = "folders = [\"Filiais\"]\n\n[[connection]]\nid = \"a\"\nname = \"x\"\nhost = \"h\"\nfolder = \"Filiais\"\n";
        let catalog = Catalog::from_toml(old).unwrap();
        assert!(catalog.folder_colors.is_empty());
        assert!(!catalog.connections[0].favorite && catalog.connections[0].last_used.is_none());
        let text = catalog.to_toml();
        assert!(!text.contains("favorite") && !text.contains("last_used") && !text.contains("folder_colors"));
    }

    #[test]
    fn renaming_a_group_carries_subgroups_connections_and_colors() {
        let mut catalog = Catalog {
            folder_credentials: BTreeMap::new(),
            folder_sftp: BTreeMap::new(),
            view_only_folders: BTreeSet::new(),
            commands: vec![],
            teams: vec![],
            publish: BTreeMap::new(),
            folders: vec!["Filiais/Filial 117".into(), "Filiais 2".into()],
            folder_colors: BTreeMap::from([("Filiais/Filial 117".into(), "#ff0000".into())]),
            connections: vec![machine("A", "Filiais/Filial 117", &[]), machine("B", "Filiais 2", &[])],
        };
        catalog.normalize();
        catalog.rename_folder("Filiais", "Empresa/Filiais");
        assert_eq!(
            catalog.folders,
            ["Empresa", "Empresa/Filiais", "Empresa/Filiais/Filial 117", "Filiais 2"]
        );
        assert_eq!(catalog.connections[0].folder, "Empresa/Filiais/Filial 117");
        assert_eq!(catalog.connections[1].folder, "Filiais 2");
        assert!(catalog.folder_colors.contains_key("Empresa/Filiais/Filial 117"));
    }

    #[test]
    fn hash_words_look_only_at_tags() {
        let connection = machine("Estação 301", "ops", &["web"]);
        assert!(connection.matches("#we"));
        assert!(!connection.matches("#ops"));
    }

    #[test]
    fn missing_fields_take_defaults() {
        let catalog = Catalog::from_toml("[[connection]]\nid = \"a\"\nname = \"x\"\nhost = \"h\"\n").unwrap();
        let connection = &catalog.connections[0];
        assert_eq!(connection.services, Services::default());
        assert_eq!((connection.vnc.port, connection.ssh.port), (5900, 22));
        assert!(Catalog::from_toml("connection = 3").is_err());
    }

    #[test]
    fn search_matches_every_word_anywhere() {
        let connection = machine("Estação 301", "Filial 117", &["web"]);
        assert!(connection.matches("117 301"));
        assert!(connection.matches("WEB 192.0.2"));
        assert!(connection.matches(""));
        assert!(!connection.matches("117 302"));
    }

    #[test]
    fn folders_hold_their_subfolders() {
        let mut catalog = Catalog {
            folder_credentials: BTreeMap::new(),
            folder_sftp: BTreeMap::new(),
            view_only_folders: BTreeSet::new(),
            commands: vec![],
            teams: vec![],
            publish: BTreeMap::new(),
            folders: vec![],
            folder_colors: BTreeMap::new(),
            connections: vec![
                machine("A", "Filiais/Filial 117", &[]),
                machine("B", "Filiais/Filial 2280", &[]),
            ],
        };
        catalog.normalize();
        let names = |folder| {
            catalog
                .connections
                .iter()
                .filter(|c| c.in_folder(folder))
                .map(|c| c.name.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(names("Filiais"), ["A", "B"]);
        assert_eq!(names("Filiais/Filial 117"), ["A"]);
        assert_eq!(names(""), ["A", "B"]);
    }

    #[test]
    fn deleting_a_group_moves_what_is_inside() {
        let mut catalog = Catalog {
            folders: vec!["Filiais/Filial 117/Estações".into(), "Quiosques".into()],
            connections: vec![
                machine("A", "Filiais/Filial 117", &[]),
                machine("B", "Filiais/Filial 117/Estações", &[]),
                machine("C", "Filiais/Filial 204", &[]),
            ],
            commands: vec![
                SavedCommand {
                    name: "carga".into(),
                    scope: "Filiais/Filial 117/Estações".into(),
                    ..Default::default()
                },
                SavedCommand { name: "uptime".into(), ..Default::default() },
            ],
            ..Catalog::default()
        };
        catalog.folder_colors.insert("Filiais/Filial 117".into(), "#55a6e6".into());
        catalog.normalize();
        assert_eq!(
            catalog.delete_folder("Filiais/Filial 117", "Filiais/Filial 117/Estações"),
            0,
            "not into itself"
        );
        assert_eq!(catalog.delete_folder("Filiais/Filial 117", "Filiais"), 2);
        let folder = |name: &str| catalog.connections.iter().find(|c| c.name == name).unwrap().folder.clone();
        assert_eq!([folder("A"), folder("B"), folder("C")], ["Filiais", "Filiais", "Filiais/Filial 204"]);
        assert_eq!(catalog.folders, ["Filiais", "Filiais/Filial 204", "Quiosques"]);
        assert!(catalog.folder_colors.is_empty());
        assert_eq!(catalog.commands[0].scope, "Filiais");
        assert_eq!(catalog.commands[1].scope, "");
        assert_eq!(catalog.delete_folder("Quiosques", ""), 0);
        assert_eq!(catalog.delete_folder("Filiais", ""), 3);
        assert!(catalog.folders.is_empty());
        assert!(catalog.connections.iter().all(|c| c.folder.is_empty()));
    }

    #[test]
    fn import_replaces_by_id_and_adds_the_rest() {
        let first = machine("Estação 301", "Filial 117", &[]);
        let mut catalog = Catalog {
            folder_credentials: BTreeMap::new(),
            folder_sftp: BTreeMap::new(),
            view_only_folders: BTreeSet::new(),
            commands: vec![],
            teams: vec![],
            publish: BTreeMap::new(),
            folders: vec![],
            folder_colors: BTreeMap::new(),
            connections: vec![first.clone()],
        };
        catalog.folder_colors.insert("Filial 117".into(), "#000000".into());
        let renamed = Connection { name: "Estação 301 novo".into(), ..first };
        let command = SavedCommand { name: "uptime".into(), command: "uptime".into(), ..Default::default() };
        let other = Catalog {
            folder_credentials: BTreeMap::new(),
            folder_sftp: BTreeMap::new(),
            view_only_folders: BTreeSet::new(),
            commands: vec![command.clone()],
            teams: vec![],
            publish: BTreeMap::new(),
            folders: vec!["Vazia".into()],
            folder_colors: BTreeMap::from([
                ("Filial 117".into(), "#ffffff".into()),
                ("Vazia".into(), "#3b82f6".into()),
            ]),
            connections: vec![
                renamed,
                Connection { host: "192.0.2.11".into(), ..machine("Estação 302", "Filial 117", &[]) },
            ],
        };
        assert_eq!(catalog.import(other), Imported { count: 2, replaced: 1 });
        let names: Vec<_> = catalog.connections.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Estação 301 novo", "Estação 302"]);
        assert_eq!(catalog.folder_colors["Filial 117"], "#000000", "the color here stays");
        assert_eq!(catalog.folder_colors["Vazia"], "#3b82f6");
        assert_eq!(catalog.commands, [command]);
        let same = catalog.clone();
        assert_eq!(catalog.import(same).replaced, 0, "an identical connection is no replacement");
    }

    #[test]
    fn an_import_matches_the_host_in_the_group_and_keeps_what_is_of_this_person() {
        let mut mine = machine("PDV 1", "Loja 2", &[]);
        mine.favorite = true;
        mine.last_used = Some(5);
        let mut catalog = Catalog { connections: vec![mine.clone()], ..Catalog::default() };
        catalog.commands.push(SavedCommand {
            name: "Disco".into(),
            command: "df".into(),
            ..Default::default()
        });
        let mut file = machine("Caixa 1", "Loja 2", &[]);
        file.id = new_id();
        file.favorite = false;
        file.last_used = Some(99);
        let elsewhere = machine("Caixa 1", "Loja 3", &[]);
        let team = Connection { folder: "@n2/Rede".into(), ..machine("Sensor", "", &[]) };
        let other = Catalog {
            connections: vec![file, elsewhere, team],
            commands: vec![SavedCommand {
                name: "Disco".into(),
                command: "df -h".into(),
                ..Default::default()
            }],
            ..Catalog::default()
        };
        assert_eq!(catalog.import(other.clone()), Imported { count: 2, replaced: 1 });
        let again = catalog.clone();
        assert_eq!(catalog.import(other), Imported { count: 2, replaced: 0 }, "a second import adds nothing");
        assert_eq!(catalog, again);
        let names: Vec<_> =
            catalog.connections.iter().map(|c| (c.name.as_str(), c.folder.as_str())).collect();
        assert_eq!(names, [("Caixa 1", "Loja 2"), ("Caixa 1", "Loja 3")]);
        let first = &catalog.connections[0];
        assert_eq!((first.id.as_str(), first.favorite, first.last_used), (mine.id.as_str(), true, Some(5)));
        assert_eq!(catalog.connections[1].last_used, None);
        assert_eq!(catalog.commands[0].command, "df -h");
    }

    #[test]
    fn two_machines_of_a_file_on_one_host_stay_two() {
        let mut first = machine("Container A", "Docker", &[]);
        first.ssh.port = 2201;
        let mut second = machine("Container B", "Docker", &[]);
        second.ssh.port = 2202;
        let file = Catalog { connections: vec![first, second], ..Catalog::default() };
        let mut catalog = Catalog::default();
        assert_eq!(catalog.import(file.clone()), Imported { count: 2, replaced: 0 });
        assert_eq!(catalog.connections.len(), 2);
        // Again, as the export of this very catalog: nothing new.
        let exported = Catalog { connections: catalog.connections.clone(), ..Catalog::default() };
        assert_eq!(catalog.import(exported), Imported { count: 2, replaced: 0 });
        let names: Vec<_> = catalog.connections.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Container A", "Container B"]);
    }

    #[test]
    fn an_imported_command_leaves_a_team_command_of_the_same_name_alone() {
        let team = SavedCommand {
            name: "Disco".into(),
            command: "df".into(),
            scope: "@n2".into(),
            ..Default::default()
        };
        let mut catalog = Catalog { commands: vec![team.clone()], ..Catalog::default() };
        let mine = SavedCommand { name: "Disco".into(), command: "df -h".into(), ..Default::default() };
        catalog.import(Catalog { commands: vec![mine.clone()], ..Catalog::default() });
        assert_eq!(catalog.commands, [team, mine]);
    }

    #[test]
    fn typed_folders_and_tags_are_cleaned() {
        assert_eq!(clean_folder(" Filiais / /Filial 117/ "), "Filiais/Filial 117");
        assert_eq!(parse_tags("ops, web desktop,,ops"), ["ops", "web desktop"]);
        assert!(machine("A", "", &[]).tunnels_vnc());
    }

    #[test]
    fn save_and_load_through_a_file() {
        let dir = std::env::temp_dir().join(format!("trinect-catalog-{}", std::process::id()));
        let path = dir.join("catalog.toml");
        assert_eq!(Catalog::load(&path).unwrap(), Catalog::default());
        let mut catalog = Catalog {
            folder_credentials: BTreeMap::new(),
            folder_sftp: BTreeMap::new(),
            view_only_folders: BTreeSet::new(),
            commands: vec![],
            teams: vec![],
            publish: BTreeMap::new(),
            folders: vec![],
            folder_colors: BTreeMap::new(),
            connections: vec![machine("Estação 301", "Filial 117", &[])],
        };
        catalog.normalize();
        catalog.save(&path).unwrap();
        assert_eq!(Catalog::load(&path).unwrap(), catalog);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // Windows may refuse a rename over a file another rename is replacing
    // at that instant (access denied), which is not what this checks.
    #[cfg(unix)]
    #[test]
    fn writes_at_once_to_one_file_each_land_whole_and_leave_no_temporary() {
        let dir = std::env::temp_dir().join(format!("trinect-atomic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("catalog.toml");
        let texts: Vec<String> = (0..8).map(|n| format!("{n}\n").repeat(10_000)).collect();
        std::thread::scope(|scope| {
            for text in &texts {
                let path = &path;
                scope.spawn(move || {
                    for _ in 0..10 {
                        write_atomically(path, text).unwrap();
                    }
                });
            }
        });
        let written = std::fs::read_to_string(&path).unwrap();
        assert!(texts.contains(&written), "one write whole, never a mix");
        let files: Vec<_> =
            std::fs::read_dir(&dir).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        assert_eq!(files, ["catalog.toml"], "no temporary left behind");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_catalog_that_did_not_load_is_copied_aside_before_the_first_save() {
        let dir = std::env::temp_dir().join(format!("trinect-unreadable-{}", std::process::id()));
        let path = dir.join("catalog.toml");
        std::fs::create_dir_all(&dir).unwrap();
        let broken = "[[connection]]\nid = \"a\"\nname = \"x\n";
        std::fs::write(&path, broken).unwrap();
        let (mut store, catalog, error) = Store::<Catalog>::open(path.clone());
        assert!(error.is_some_and(|error| error.contains("catalog.toml")));
        assert_eq!(catalog, Catalog::default());
        let mine = Catalog { connections: vec![machine("Nova", "", &[])], ..Catalog::default() };
        let kept = store.save(&mine).unwrap().kept.expect("the broken file is kept");
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), broken);
        assert_eq!(Catalog::load(&path).unwrap().connections.len(), 1);
        assert!(store.save(&mine).unwrap().kept.is_none(), "one copy, before the first save");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn two_windows_saving_the_same_catalog_keep_both_changes() {
        let dir = std::env::temp_dir().join(format!("trinect-two-windows-{}", std::process::id()));
        let path = dir.join("catalog.toml");
        let _ = std::fs::remove_dir_all(&dir);
        let start = Catalog { connections: vec![machine("A", "Rede", &[])], ..Catalog::default() };
        start.save(&path).unwrap();
        let (mut first, mut first_catalog, _) = Store::<Catalog>::open(path.clone());
        let (mut second, mut second_catalog, _) = Store::<Catalog>::open(path.clone());
        first_catalog.upsert(Connection { id: "x".into(), ..machine("X", "Lab", &[]) });
        assert!(first.save(&first_catalog).unwrap().merged.is_none());
        let a = second_catalog.connections[0].id.clone();
        second_catalog.connections[0].last_used = Some(1_764_500_000);
        second_catalog.folders.push("Vazio".into());
        let merged = second.save(&second_catalog).unwrap().merged.expect("the other window wrote it");
        let on_disk = Catalog::load(&path).unwrap();
        assert_eq!(merged, on_disk);
        assert!(on_disk.get("x").is_some(), "the connection of the first window stays");
        assert_eq!(on_disk.get(&a).unwrap().last_used, Some(1_764_500_000));
        assert!(
            on_disk.folders.contains(&"Vazio".to_string()) && on_disk.folders.contains(&"Lab".to_string())
        );
        assert!(first.save(&first_catalog).unwrap().merged.is_some(), "and the first one sees the second");
        assert_eq!(Catalog::load(&path).unwrap().get(&a).unwrap().last_used, Some(1_764_500_000));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rebase_takes_mine_where_it_changed_and_theirs_elsewhere() {
        let base = Catalog {
            connections: vec![machine("A", "", &[]), machine("B", "", &[]), machine("C", "", &[])],
            ..Catalog::default()
        };
        let (a, b, c) =
            (base.connections[0].id.clone(), base.connections[1].id.clone(), base.connections[2].id.clone());
        let mut mine = base.clone();
        mine.remove(&a);
        mine.connections.iter_mut().find(|x| x.id == b).unwrap().host = "mine".into();
        let mut theirs = base.clone();
        theirs.connections.iter_mut().find(|x| x.id == c).unwrap().host = "theirs".into();
        theirs.folder_colors.insert("Rede".into(), "#3b82f6".into());
        theirs.view_only_folders.insert("Rede".into());
        let merged = Catalog::rebase(&base, &mine, &theirs);
        assert!(merged.get(&a).is_none());
        assert_eq!(merged.get(&b).unwrap().host, "mine");
        assert_eq!(merged.get(&c).unwrap().host, "theirs");
        assert_eq!(merged.folder_colors.len(), 1);
        assert!(merged.view_only_folders.contains("Rede"), "a group made view-only elsewhere stays so");
    }

    #[test]
    fn rebase_keeps_the_fields_each_window_changed_in_one_connection() {
        let mut base = Catalog {
            connections: vec![Connection { id: "a".into(), ..Connection::new() }],
            ..Catalog::default()
        };
        base.normalize();
        let mut mine = base.clone();
        mine.connections[0].last_used = Some(7);
        let mut theirs = base.clone();
        theirs.connections[0].ssh.port = 2222;
        let merged = Catalog::rebase(&base, &mine, &theirs);
        let a = merged.get("a").unwrap();
        assert_eq!((a.last_used, a.ssh.port), (Some(7), 2222));
    }

    #[test]
    fn an_import_keeps_settings_of_the_empty_path_out() {
        let mut catalog = Catalog::default();
        let mut other = Catalog::default();
        other
            .folder_credentials
            .insert(String::new(), GroupCredential { user: "root".into(), ..Default::default() });
        catalog.import(other);
        assert!(catalog.folder_credentials.is_empty());
    }

    #[test]
    fn rebase_merges_each_team_and_saved_command() {
        let team = |id: &str| crate::team::Source::new(id.into(), id.to_uppercase(), String::new());
        let command =
            |name: &str| SavedCommand { name: name.into(), command: "uptime".into(), ..Default::default() };
        let base = Catalog {
            teams: vec![team("t1"), team("t2")],
            commands: vec![command("a"), command("b")],
            ..Catalog::default()
        };
        // Each window synced a different team and edited its own command.
        let mut mine = base.clone();
        mine.teams[1].synced = Some(2);
        mine.teams[1].unloaded = true;
        mine.commands[0].command = "df -h".into();
        let mut theirs = base.clone();
        theirs.teams[0].synced = Some(1);
        theirs.teams.push(team("t3"));
        theirs.commands.retain(|c| c.name != "b");
        let merged = Catalog::rebase(&base, &mine, &theirs);
        let synced: Vec<_> = merged.teams.iter().map(|t| (t.id.as_str(), t.synced)).collect();
        assert_eq!(synced, [("t1", Some(1)), ("t2", Some(2)), ("t3", None)]);
        let commands: Vec<_> =
            merged.commands.iter().map(|c| (c.name.as_str(), c.command.as_str())).collect();
        assert_eq!(commands, [("a", "df -h")]);
        // The flag of this process alone is no change to the file.
        let mut flagged = Catalog { teams: vec![team("t1")], ..Catalog::default() };
        flagged.teams[0].unloaded = true;
        assert_eq!(flagged.teams, vec![team("t1")]);
    }

    #[test]
    fn the_sftp_tree_opens_in_the_folder_of_the_connection_or_of_its_group() {
        let start =
            |dir: &str| SftpStart { dir: dir.into(), sort: crate::sftp::Sort::Modified, ascending: false };
        let mut catalog = Catalog {
            connections: vec![
                machine("Estação 301", "Filiais/Filial 117", &[]),
                machine("Outra", "Lab", &[]),
            ],
            folder_sftp: BTreeMap::from([("Filiais".into(), start("/var/log"))]),
            ..Catalog::default()
        };
        let found = |catalog: &Catalog, index: usize| {
            catalog.sftp_start(&catalog.connections[index]).map(|start| start.dir.clone())
        };
        assert_eq!(found(&catalog, 0).as_deref(), Some("/var/log"), "from a parent group");
        assert_eq!(found(&catalog, 1), None);
        catalog.connections[0].sftp_start = Some(start("/opt/pdv"));
        assert_eq!(found(&catalog, 0).as_deref(), Some("/opt/pdv"), "its own wins");
        catalog.normalize();

        let text = catalog.to_toml();
        assert!(text.contains("[folder_sftp.Filiais]") && text.contains("sort = \"modified\""));
        assert_eq!(Catalog::from_toml(&text).unwrap(), catalog);

        catalog.rename_folder("Filiais", "Lojas");
        assert!(catalog.folder_sftp.contains_key("Lojas"));
        catalog.delete_folder("Lojas", "");
        assert!(catalog.folder_sftp.is_empty());
    }

    #[test]
    fn a_catalog_of_a_later_format_is_refused_not_read_as_empty() {
        let newer = "format = 2\n\n[[connection]]\nid = \"a\"\nname = \"x\"\nhost = \"h\"\n";
        assert!(Catalog::from_toml(newer).unwrap_err().contains('2'));
        let catalog = Catalog { connections: vec![machine("A", "", &[])], ..Catalog::default() };
        let text = catalog.to_toml();
        assert!(text.starts_with(&format!("format = {FORMAT}\n")));
        assert_eq!(Catalog::from_toml(&text).unwrap(), catalog);
    }

    #[test]
    fn the_exported_catalog_leaves_out_where_groups_are_published() {
        let mut catalog = Catalog::default();
        catalog.publish.insert("Filiais".into(), crate::team_publish::Publish::default());
        assert!(catalog.exported().publish.is_empty());
        assert!(!catalog.exported().to_toml().contains("publish"));
    }

    #[test]
    fn group_credentials_reach_the_connections_that_inherit() {
        let mut catalog = Catalog {
            connections: vec![
                machine("Estação 301", "Filiais/Filial 117", &[]),
                machine("Estação 302", "Filiais/Filial 117", &[]),
            ],
            ..Catalog::default()
        };
        catalog.connections[0].inherit = true;
        catalog.connections[1].ssh.user = "own".into();
        catalog.normalize();
        assert!(catalog.connections[0].inherit, "it waits for a credential of its group");
        assert!(catalog.connections[0].inherited_vaults.is_empty());

        let credential = GroupCredential {
            id: "g1".into(),
            user: "ops".into(),
            auth: CredentialAuth::Key,
            key_file: Some("~/.ssh/filial117".into()),
            jump: catalog.connections[0].id.clone(),
            forwards: Vec::new(),
            host_keys: None,
        };
        catalog.folder_credentials.insert("Filiais".into(), credential.clone());
        catalog.normalize();
        let (group, found) = group_credential(&catalog.folder_credentials, "Filiais/Filial 117").unwrap();
        assert_eq!((group, found), ("Filiais", &credential));
        let inherited = &catalog.connections[0].ssh;
        assert_eq!(
            (inherited.user.as_str(), inherited.key_file.as_deref()),
            ("ops", Some(Path::new("~/.ssh/filial117")))
        );
        assert!(inherited.jump.is_empty(), "a connection is never its own jump");
        assert_eq!(catalog.connections[0].inherited_vaults, ["group-g1"]);
        assert_eq!(catalog.connections[1].ssh.user, "own", "without inherit the login stays");
        assert!(catalog.connections[1].inherited_vaults.is_empty());

        let text = catalog.to_toml();
        assert_eq!(Catalog::from_toml(&text).unwrap(), catalog);
        catalog.rename_folder("Filiais", "Empresa");
        let (_, renamed) = group_credential(&catalog.folder_credentials, "Empresa/Filial 117").unwrap();
        assert_eq!(renamed.vault_id(), "group-g1", "the passwords stay with the renamed group");
        let edited = GroupCredential { id: String::new(), user: "web".into(), ..credential.clone() };
        catalog.set_group_credential("Empresa", Some(edited));
        assert_eq!(catalog.folder_credentials["Empresa"].id, "g1", "editing keeps the vault");
        assert!(catalog.set_group_credential("Empresa", None).is_empty());
        assert!(catalog.connections[0].inherit, "removing the credential keeps the switch");
        assert_eq!(catalog.connections[0].ssh.user, "web", "and the last login");
        assert!(catalog.connections[0].inherited_vaults.is_empty());
        catalog.set_group_credential("Empresa", Some(credential));
        catalog.connections.clear();
        catalog.delete_folder("Empresa", "");
        assert!(catalog.folder_credentials.is_empty());
    }

    #[test]
    fn group_forwards_reach_every_connection_of_the_group() {
        let forward = |listen: u16, port: u16| Forward {
            remote: false,
            listen,
            host: "127.0.0.1".into(),
            port,
            auto: true,
            note: String::new(),
        };
        let mut catalog = Catalog {
            connections: vec![
                machine("Estação 301", "Filiais/Filial 117", &[]),
                machine("Estação 302", "Matriz", &[]),
            ],
            ..Catalog::default()
        };
        catalog.connections[0].ssh.forwards = vec![forward(8080, 80)];
        catalog.normalize();
        let group = GroupCredential {
            forwards: vec![forward(8080, 8000), forward(15432, 5432)],
            ..Default::default()
        };
        catalog.set_group_credential("Filiais", Some(group));
        // Without "inherit": the forwards are not a credential.
        assert!(!catalog.connections[0].inherit);
        assert_eq!(catalog.connections[0].forwards(), [forward(8080, 80), forward(15432, 5432)]);
        assert!(catalog.connections[1].forwards().is_empty());
        let text = catalog.to_toml();
        assert_eq!(Catalog::from_toml(&text).unwrap(), catalog);
    }

    #[test]
    fn the_nearest_group_that_sets_host_keys_decides() {
        let text = r#"
            [folder_credential.Filiais]
            host_keys = "accept-new"

            [folder_credential."Filiais/Matriz"]
            host_keys = "ask"

            [[connection]]
            id = "a"
            name = "Estação 301"
            host = "192.0.2.1"
            folder = "Filiais/Filial 117"

            [[connection]]
            id = "b"
            name = "Servidor"
            host = "192.0.2.2"
            folder = "Filiais/Matriz/Rack"

            [[connection]]
            id = "c"
            name = "Fora"
            host = "192.0.2.3"
        "#;
        let catalog = Catalog::from_toml(text).unwrap();
        let of = |id: &str| catalog.get(id).unwrap().group_host_keys;
        assert_eq!(of("a"), Some(HostKeys::AcceptNew), "without inherit too");
        assert_eq!(of("b"), Some(HostKeys::Ask));
        assert_eq!(of("c"), None);
        let saved = catalog.to_toml();
        assert!(saved.contains("host_keys = \"accept-new\""), "{saved}");
        assert_eq!(Catalog::from_toml(&saved).unwrap(), catalog);
    }

    #[test]
    fn an_unknown_host_keys_value_leaves_the_group_on_the_preference() {
        let text = r#"
            [folder_credential.Filiais]
            user = "ops"
            host_keys = "accept_new"

            [folder_credential.Matriz]
            host_keys = 1

            [[connection]]
            id = "a"
            name = "Estação 301"
            host = "192.0.2.1"
            folder = "Filiais"

            [[connection]]
            id = "b"
            name = "Servidor"
            host = "192.0.2.2"
            folder = "Matriz"
        "#;
        let catalog = Catalog::from_toml(text).unwrap();
        assert_eq!(catalog.connections.len(), 2);
        assert_eq!(catalog.folder_credentials["Filiais"].user, "ops");
        assert_eq!(catalog.folder_credentials["Filiais"].host_keys, None);
        assert_eq!(catalog.get("a").unwrap().group_host_keys, None);
        assert_eq!(catalog.get("b").unwrap().group_host_keys, None);
    }

    #[test]
    fn group_passwords_come_from_every_level_and_a_vnc_only_credential_keeps_the_login() {
        let mut catalog = Catalog {
            connections: vec![
                machine("Estação 301", "Filiais/Filial 117/Estações", &[]),
                machine("Estação 302", "Filiais", &[]),
            ],
            ..Catalog::default()
        };
        catalog.connections[0].ssh.user = "root".into();
        catalog.normalize();
        let vnc_only = GroupCredential { id: "estacoes".into(), ..GroupCredential::default() };
        let login =
            GroupCredential { id: "filiais".into(), user: "ops".into(), ..GroupCredential::default() };
        catalog.set_group_credential("Filiais/Filial 117/Estações", Some(vnc_only));
        catalog.set_group_credential("Filiais", Some(login));
        assert!(catalog.connections[0].inherited_vaults.is_empty(), "off until asked");

        let ids = vec![catalog.connections[0].id.clone(), catalog.connections[1].id.clone()];
        assert_eq!(catalog.inherit_group_credentials(&ids), 2);
        assert_eq!(catalog.inherit_group_credentials(&ids), 0, "already inheriting");
        let web = &catalog.connections[0];
        assert_eq!(web.inherited_vaults, ["group-estacoes", "group-filiais"], "nearest first");
        assert_eq!(web.ssh.user, "ops", "the login comes from the nearest group that has one");
        assert_eq!(catalog.connections[1].inherited_vaults, ["group-filiais"]);
    }

    #[test]
    fn saved_commands_round_trip_and_follow_their_group() {
        let text = "[[command]]\nname = \"Disco\"\ncmd = \"df -h\"\n\n[[command]]\nname = \"Nginx\"\ncmd = \"systemctl restart nginx\"\nscope = \"Filiais\"\nconfirm = true\n";
        let catalog: Catalog = toml::from_str(text).unwrap();
        assert_eq!(catalog.commands.len(), 2);
        assert_eq!(toml::from_str::<Catalog>(&toml::to_string(&catalog).unwrap()).unwrap(), catalog);
        let (all, scoped) = (&catalog.commands[0], &catalog.commands[1]);
        assert!(all.applies_to("Servidores") && all.applies_to(""));
        assert!(scoped.applies_to("Filiais") && scoped.applies_to("Filiais/Filial 117"));
        assert!(!scoped.applies_to("Filiais2") && !scoped.applies_to(""));
        assert!(!all.needs_confirm() && scoped.needs_confirm());
    }

    #[test]
    fn a_command_without_a_line_is_not_saved() {
        let blank = SavedCommand { name: "Novo comando".into(), ..Default::default() };
        let disk = SavedCommand { name: "Disco".into(), command: "df -h".into(), ..Default::default() };
        let catalog = Catalog { commands: vec![blank, disk.clone()], ..Catalog::default() };
        assert_eq!(Catalog::from_toml(&catalog.to_toml()).unwrap().commands, [disk]);
    }

    #[test]
    fn view_only_follows_the_group_unless_the_connection_says_otherwise() {
        let mut catalog = Catalog {
            connections: vec![
                machine("Caixa", "Filiais/Filial 117/Caixas", &[]),
                Connection {
                    vnc: VncSettings { view_only: Some(false), ..Default::default() },
                    ..machine("Gerência", "Filiais/Filial 117", &[])
                },
                machine("Servidor", "Filiais2", &[]),
                Connection {
                    vnc: VncSettings { view_only: Some(true), ..Default::default() },
                    ..machine("Avulsa", "", &[])
                },
            ],
            ..Catalog::default()
        };
        catalog.view_only_folders.insert("Filiais".into());
        catalog.normalize();
        let opens = |catalog: &Catalog, name: &str| {
            catalog.opens_view_only(catalog.connections.iter().find(|c| c.name == name).unwrap())
        };
        assert!(opens(&catalog, "Caixa"), "a subgroup takes the group's choice");
        assert!(!opens(&catalog, "Gerência"), "the connection overrides its group");
        assert!(!opens(&catalog, "Servidor"), "a sibling with the same prefix is apart");
        assert!(opens(&catalog, "Avulsa"));

        let text = catalog.to_toml();
        assert!(text.contains("view_only_folders") && text.contains("view_only = false"));
        assert_eq!(Catalog::from_toml(&text).unwrap(), catalog);

        catalog.rename_folder("Filiais", "Lojas");
        assert!(catalog.view_only_folders.contains("Lojas") && opens(&catalog, "Caixa"));
        catalog.delete_folder("Lojas", "");
        assert!(catalog.view_only_folders.is_empty() && !opens(&catalog, "Caixa"));
    }
}
