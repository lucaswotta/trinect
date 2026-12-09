//! Team catalogs: a catalog TOML in a shared folder or a git repository,
//! or a spreadsheet (CSV) kept elsewhere, read-only,
//! shown in the sidebar under groups prefixed with `@<id>/`. Synced only
//! when the user asks. Passwords never travel: `Connection` has no field
//! for them, and unknown fields of the shared file are dropped on read.
//!
//! Each team keeps, under `teams/<id>/` of the configuration folder,
//! `local.toml` (the copy shown, with the user's edits and favorites),
//! `base.toml` (the shared file as of the last sync, for the three-way
//! merge) and, for git, `repo/` (a clone driven by the system `git`, which
//! already has the user's credentials).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::catalog::{self, Catalog, Connection, FOLDER_SEPARATOR};
use crate::i18n::t;

/// The file read from and written to a team git repository.
pub const REPO_FILE: &str = "catalog.toml";
/// Group of the team connections the shared file leaves without one, as
/// `addTeam` of the mockup.
pub const DEFAULT_GROUP: &str = "Geral";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Folder,
    Git,
    /// A CSV kept by an inventory or a spreadsheet, read as the import
    /// reads it. Always read-only: the app never writes the sheet.
    Csv,
    /// A CSV or JSON list served at an HTTPS address, read-only as a sheet.
    Url,
    /// The CSV or JSON printed by a command or script of this machine,
    /// read-only as a sheet.
    Command,
}

impl Kind {
    /// A list kept elsewhere (an inventory, a spreadsheet, a script): read
    /// only, with a preview of the changes before they apply.
    pub fn is_sheet(self) -> bool {
        matches!(self, Self::Csv | Self::Url | Self::Command)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// "Somente leitura": nothing of it changes here but the favorites.
    Ro,
    /// "Pode editar": edits go to everyone at the next sync.
    Rw,
}

#[derive(Debug, Clone, Eq, Serialize, Deserialize)]
pub struct Source {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    /// Path of the TOML or CSV file, or the URL or path of the git
    /// repository.
    #[serde(rename = "src")]
    pub source: String,
    pub mode: Mode,
    /// Unix seconds of the last sync that ended well.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub synced: Option<u64>,
    /// `local.toml` did not load at startup. The team then has no
    /// connections here, so it is neither written, synced nor edited: an
    /// empty copy would read, at the next sync, as every team connection
    /// deleted here.
    #[serde(skip)]
    pub unloaded: bool,
}

/// `unloaded` is of this process alone; the files never hold it, so two
/// windows comparing their team lists must not see it as a change.
impl PartialEq for Source {
    fn eq(&self, other: &Self) -> bool {
        (&self.id, &self.name, self.kind, &self.source, self.mode, self.synced)
            == (&other.id, &other.name, other.kind, &other.source, other.mode, other.synced)
    }
}

impl Source {
    /// Nothing of it changes here but the favorites: a read-only team, or
    /// one whose `local.toml` did not load.
    pub fn read_only(&self) -> bool {
        self.mode == Mode::Ro || self.kind.is_sheet() || self.unloaded
    }

    /// `@id`, the root of its groups in the app catalog.
    pub fn root(&self) -> String {
        format!("@{}", self.id)
    }
}

/// The team id of a group path as `@n2/Filial Norte`.
pub fn team_id(folder: &str) -> Option<&str> {
    folder.strip_prefix('@').map(|rest| rest.split(FOLDER_SEPARATOR).next().unwrap_or(rest))
}

/// `@n2/Filial Norte` as `Filial Norte`, the path inside the team file.
pub fn inner_folder(folder: &str) -> &str {
    match folder.strip_prefix('@') {
        Some(rest) => rest.split_once(FOLDER_SEPARATOR).map_or("", |(_, inner)| inner),
        None => folder,
    }
}

fn prefixed(id: &str, folder: &str) -> String {
    let folder = if folder.is_empty() { DEFAULT_GROUP } else { folder };
    format!("@{id}{FOLDER_SEPARATOR}{folder}")
}

/// The connection as it goes to the team: the favorite and the last use
/// are of each person.
pub fn shared(connection: &Connection) -> Connection {
    Connection { favorite: false, last_used: None, ..connection.clone() }
}

fn shared_catalog(part: &Catalog) -> Catalog {
    Catalog { connections: part.connections.iter().map(shared).collect(), ..part.clone() }
}

/// The part of the app catalog that belongs to team `id`, with the paths
/// inside the team file.
pub fn part(catalog: &Catalog, id: &str) -> Catalog {
    let mine = |folder: &str| team_id(folder) == Some(id);
    let mut part = Catalog {
        folders: catalog.folders.iter().filter(|f| mine(f)).map(|f| inner_folder(f).to_string()).collect(),
        folder_colors: catalog
            .folder_colors
            .iter()
            .filter(|(f, _)| mine(f))
            .map(|(f, color)| (inner_folder(f).to_string(), color.clone()))
            .collect(),
        connections: catalog
            .connections
            .iter()
            .filter(|c| mine(&c.folder))
            .map(|c| Connection { folder: inner_folder(&c.folder).to_string(), ..c.clone() })
            .collect(),
        ..Catalog::default()
    };
    part.normalize();
    part
}

/// Takes every group, color and connection of team `id` out of the app
/// catalog.
pub fn detach(catalog: &mut Catalog, id: &str) {
    let mine = |folder: &str| team_id(folder) == Some(id);
    catalog.connections.retain(|c| !mine(&c.folder));
    catalog.folders.retain(|f| !mine(f));
    catalog.folder_colors.retain(|f, _| !mine(f));
}

/// Puts `part` in the app catalog as team `id`, in place of what it had.
/// A connection whose id is already a personal one keeps the personal.
pub fn attach(catalog: &mut Catalog, id: &str, part: &Catalog) {
    detach(catalog, id);
    catalog.folders.extend(part.folders.iter().map(|f| prefixed(id, f)));
    catalog.folder_colors.extend(part.folder_colors.iter().map(|(f, c)| (prefixed(id, f), c.clone())));
    for connection in &part.connections {
        if catalog.get(&connection.id).is_none() {
            catalog
                .connections
                .push(Connection { folder: prefixed(id, &connection.folder), ..connection.clone() });
        }
    }
    catalog.normalize();
}

/// A connection changed here and in the team since the last sync; `None`
/// is a deletion.
#[derive(Debug, Clone, PartialEq)]
pub struct Conflict {
    pub id: String,
    pub mine: Option<Connection>,
    pub theirs: Option<Connection>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Merge {
    /// The new local copy, with "mine" wherever there is a conflict.
    pub merged: Catalog,
    pub conflicts: Vec<Conflict>,
}

/// Three-way merge by connection id. `base` is the shared file as of the
/// last sync, `local` the copy here and `remote` the shared file now. A
/// read-only team takes `remote` as it is. The favorite and the last use
/// stay those of `local` and never count as a change.
pub fn merge(base: &Catalog, local: &Catalog, remote: &Catalog, mode: Mode) -> Merge {
    let personal: BTreeMap<&str, &Connection> =
        local.connections.iter().map(|c| (c.id.as_str(), c)).collect();
    let keep_personal = |connection: Connection| match personal.get(connection.id.as_str()) {
        Some(mine) => Connection { favorite: mine.favorite, last_used: mine.last_used, ..connection },
        None => connection,
    };
    if mode == Mode::Ro {
        let mut merged = remote.clone();
        merged.connections = remote.connections.iter().cloned().map(keep_personal).collect();
        merged.normalize();
        return Merge { merged, conflicts: Vec::new() };
    }
    let find = |catalog: &Catalog, id: &str| catalog.get(id).map(shared);
    let mut ids: Vec<&str> = remote.connections.iter().map(|c| c.id.as_str()).collect();
    for connection in &local.connections {
        if !ids.contains(&connection.id.as_str()) {
            ids.push(&connection.id);
        }
    }
    let mut connections = Vec::new();
    let mut conflicts = Vec::new();
    for id in ids {
        let (b, l, r) = (find(base, id), find(local, id), find(remote, id));
        let chosen = if l == b || l == r {
            r
        } else if r == b {
            l
        } else {
            conflicts.push(Conflict { id: id.to_string(), mine: l.clone(), theirs: r });
            l
        };
        connections.extend(chosen.map(keep_personal));
    }
    let set = |catalog: &Catalog| catalog.folders.iter().cloned().collect::<BTreeSet<_>>();
    let (base_folders, local_folders) = (set(base), set(local));
    let mut folders = set(remote);
    folders.extend(local_folders.difference(&base_folders).cloned());
    folders.retain(|f| local_folders.contains(f) || !base_folders.contains(f));
    let mut folder_colors = remote.folder_colors.clone();
    for (folder, color) in &local.folder_colors {
        if base.folder_colors.get(folder) != Some(color) {
            folder_colors.insert(folder.clone(), color.clone());
        }
    }
    let mut merged = Catalog {
        folders: folders.into_iter().collect(),
        folder_colors,
        folder_credentials: Default::default(),
        folder_sftp: Default::default(),
        view_only_folders: Default::default(),
        connections,
        commands: remote.commands.clone(),
        teams: Vec::new(),
    };
    merged.normalize();
    Merge { merged, conflicts }
}

/// Where a team keeps its files in the configuration folder.
pub fn dir(config_dir: &Path, id: &str) -> PathBuf {
    config_dir.join("teams").join(id)
}

/// A missing `local.toml` is rebuilt from `base.toml`, the team file as of
/// the last sync: an empty copy would read, at the next sync, as every
/// team connection deleted here.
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

/// Writes the shared file a sync settled on as the base of the next merge.
/// The interface calls it after `local.toml` holds the sync's result: a
/// base ahead of the local copy would read, at the next sync, the
/// connections that came from the team as deleted here.
pub fn save_base(team_dir: &Path, synced: &Synced) -> Result<(), String> {
    match &synced.base {
        Some(base) => base.save(&team_dir.join("base.toml")),
        None => Ok(()),
    }
}

/// What one sync did, sent back to the interface.
#[derive(Debug, Clone, PartialEq)]
pub struct Synced {
    pub merge: Merge,
    /// Connections that came or changed from the team.
    pub received: usize,
    /// The shared file was written (and pushed, for git).
    pub published: bool,
    /// The new `base.toml`, for `save_base`; none while conflicts wait.
    pub base: Option<Catalog>,
}

/// Reads the shared file, merges it with `local` and, when the team may be
/// edited and something of here is new, writes it back. Nothing is written
/// while there is a conflict: the interface asks first and syncs again.
/// `local.toml` and `base.toml` are left to the interface: this runs while
/// the user may edit the team, and a write here would drop that edit.
pub fn sync(source: &Source, team_dir: &Path, local: &Catalog) -> Result<Synced, String> {
    sync_with(source, team_dir, local, || {})
}

/// Times a sync merges again because someone else wrote the shared file
/// between the read and the write here.
const SYNC_ATTEMPTS: usize = 5;

/// `sync`, calling `before_publish` right before the shared file is
/// written, where a test plays the other person.
fn sync_with(
    source: &Source,
    team_dir: &Path,
    local: &Catalog,
    mut before_publish: impl FnMut(),
) -> Result<Synced, String> {
    let base = Catalog::load(&team_dir.join("base.toml"))?;
    for _ in 0..SYNC_ATTEMPTS {
        let (remote, seen) = fetch(source, team_dir, &base)?;
        let mode = if source.read_only() { Mode::Ro } else { source.mode };
        let merge = merge(&base, local, &remote, mode);
        let received = merge
            .merged
            .connections
            .iter()
            .filter(|c| local.get(&c.id).map(shared).as_ref() != Some(&shared(c)))
            .count();
        if !merge.conflicts.is_empty() {
            return Ok(Synced { merge, received, published: false, base: None });
        }
        let outgoing = shared_catalog(&merge.merged);
        let published = !source.read_only() && outgoing != shared_catalog(&remote);
        if published {
            before_publish();
            if !publish(source, team_dir, &outgoing, seen.as_deref())? {
                continue;
            }
        }
        return Ok(Synced { merge, received, published, base: Some(outgoing) });
    }
    Err(format!("{}: {}", source.source, t!("team-file-busy")))
}

/// What a sync of a list kept elsewhere would change here, by connection
/// name, for the preview before it applies. Favorites and last use are of
/// each person and never count.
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

/// After a conflict, the team version becomes the base for these ids, so
/// the next merge keeps whatever the user chose for each.
pub fn settle(team_dir: &Path, conflicts: &[Conflict]) -> Result<(), String> {
    let path = team_dir.join("base.toml");
    let mut base = Catalog::load(&path)?;
    for conflict in conflicts {
        base.remove(&conflict.id);
        if let Some(theirs) = &conflict.theirs {
            base.connections.push(theirs.clone());
        }
    }
    base.save(&path)
}

/// The shared file and, for a folder, its text as read (`None` when there
/// is none yet), to tell at the write whether someone else changed it.
fn fetch(source: &Source, team_dir: &Path, base: &Catalog) -> Result<(Catalog, Option<String>), String> {
    let (mut remote, seen) = match source.kind {
        Kind::Folder => {
            let file = Path::new(&source.source);
            match std::fs::read_to_string(file) {
                Ok(text) => {
                    let remote =
                        Catalog::from_toml(&text).map_err(|error| format!("{}: {error}", file.display()))?;
                    (remote, Some(text))
                }
                // Only an editable team never synced with connections may
                // start the file. Otherwise a share not mounted would read
                // as every team connection deleted.
                Err(error)
                    if error.kind() == std::io::ErrorKind::NotFound
                        && source.mode == Mode::Rw
                        && base.connections.is_empty() =>
                {
                    (Catalog::default(), None)
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    return Err(format!("{}: {}", file.display(), t!("team-file-missing")));
                }
                Err(error) => return Err(format!("{}: {error}", file.display())),
            }
        }
        Kind::Git => {
            pull(&source.source, &team_dir.join("repo"))?;
            (Catalog::load(&team_dir.join("repo").join(REPO_FILE))?, None)
        }
        Kind::Csv => {
            let file = catalog::expand_home(&source.source);
            let table = crate::import::read_csv(&file)?;
            (sheet_catalog(&table).map_err(|error| format!("{}: {error}", file.display()))?, None)
        }
        Kind::Url => {
            let text = crate::http::get_text(&source.source)?;
            (sheet_text(&text).map_err(|error| format!("{}: {error}", source.source))?, None)
        }
        Kind::Command => {
            let text = run_command(&source.source)?;
            (sheet_text(&text).map_err(|error| format!("{}: {error}", source.source))?, None)
        }
    };
    remote.teams.clear();
    Ok((remote, seen))
}

/// A list as text: JSON when it starts as JSON, CSV otherwise.
fn sheet_text(text: &str) -> Result<Catalog, String> {
    let trimmed = text.trim_start_matches('\u{feff}').trim_start();
    if trimmed.starts_with('[') || trimmed.starts_with('{') {
        sheet_catalog(&json_table(trimmed)?)
    } else {
        sheet_catalog(&crate::import::parse_csv(text))
    }
}

/// A JSON list of machines as a sheet: an array of objects, or an object
/// whose `connections`, `hosts` or `machines` holds one. Each key is a
/// column, guessed as a CSV head is; numbers and booleans become text.
fn json_table(text: &str) -> Result<crate::import::CsvTable, String> {
    let value: serde_json::Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
    let list = match &value {
        serde_json::Value::Array(list) => list,
        serde_json::Value::Object(object) => ["connections", "hosts", "machines"]
            .iter()
            .find_map(|key| object.get(*key).and_then(serde_json::Value::as_array))
            .ok_or_else(|| t!("team-json-no-list"))?,
        _ => return Err(t!("team-json-no-list")),
    };
    let mut head: Vec<String> = Vec::new();
    for row in list.iter().filter_map(serde_json::Value::as_object) {
        for key in row.keys() {
            if !head.contains(key) {
                head.push(key.clone());
            }
        }
    }
    let cell = |value: Option<&serde_json::Value>| match value {
        Some(serde_json::Value::String(text)) => text.clone(),
        Some(serde_json::Value::Null) | None => String::new(),
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .map(|item| item.as_str().map_or_else(|| item.to_string(), str::to_owned))
            .collect::<Vec<_>>()
            .join(" "),
        Some(other) => other.to_string(),
    };
    let rows = list
        .iter()
        .filter_map(serde_json::Value::as_object)
        .map(|row| head.iter().map(|key| cell(row.get(key))).collect())
        .collect();
    Ok(crate::import::CsvTable { separator: ',', head, rows })
}

/// How long a list command may run before it is stopped.
const COMMAND_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

/// Runs the command line through the system shell and returns what it
/// printed; a command that fails or runs past `COMMAND_TIMEOUT` is an
/// error with what it wrote to stderr.
fn run_command(line: &str) -> Result<String, String> {
    use std::io::Read;
    use std::process::{Command, Stdio};

    let mut command = if cfg!(windows) {
        let mut command = Command::new("cmd");
        command.args(["/C", line]);
        command
    } else {
        let mut command = Command::new("sh");
        command.args(["-c", line]);
        command
    };
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("{line}: {error}"))?;
    // Read while it runs: a full pipe would stop the command.
    let mut stdout = child.stdout.take().expect("stdout is piped");
    let mut stderr = child.stderr.take().expect("stderr is piped");
    let out = std::thread::spawn(move || {
        let mut text = Vec::new();
        stdout.read_to_end(&mut text).map(|_| text)
    });
    let err = std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = stderr.read_to_end(&mut text);
        text
    });
    let started = std::time::Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|error| format!("{line}: {error}"))? {
            break status;
        }
        if started.elapsed() > COMMAND_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!(
                "{line}: {}",
                t!("team-command-timeout", seconds = COMMAND_TIMEOUT.as_secs())
            ));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    let output =
        out.join().map_err(|_| format!("{line}: stdout"))?.map_err(|error| format!("{line}: {error}"))?;
    let errors = String::from_utf8_lossy(&err.join().unwrap_or_default()).trim().to_owned();
    if !status.success() {
        let code = status.code().map_or_else(|| "?".into(), |code| code.to_string());
        return Err(format!("{line}: {}", t!("team-command-failed", code = code, error = errors.as_str())));
    }
    String::from_utf8(output).map_err(|_| format!("{line}: {}", t!("team-command-not-utf8")))
}

/// The connections of a sheet, its columns guessed from the head row as
/// the import does. Each id comes from the host and the group, so a row
/// keeps its favorite, passwords and thumbnail from one sync to the next
/// while its name or ports change in the sheet.
fn sheet_catalog(table: &crate::import::CsvTable) -> Result<Catalog, String> {
    let fields: Vec<_> = table.head.iter().map(|name| crate::import::guess_field(name)).collect();
    if !fields.contains(&crate::import::Field::Host) {
        return Err(t!("team-csv-no-host"));
    }
    let entries = crate::import::csv_entries(table, &fields);
    let (rows, _) = crate::import::plan(&entries, &Catalog::default());
    let mut sheet = Catalog::default();
    for row in &rows {
        let mut connection = crate::import::row_connection(row);
        connection.id = format!("csv-{:016x}", fnv1a(&format!("{}\0{}", row.host.to_lowercase(), row.group)));
        connection.folder = catalog::clean_folder(&row.group);
        if !connection.folder.is_empty() && !sheet.folders.contains(&connection.folder) {
            sheet.folders.push(connection.folder.clone());
        }
        sheet.connections.push(connection);
    }
    sheet.normalize();
    Ok(sheet)
}

/// FNV-1a, whose value does not change between Rust releases as the
/// standard hasher may: the ids it makes are kept in `local.toml`.
fn fnv1a(text: &str) -> u64 {
    text.bytes()
        .fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3))
}

/// Writes the shared file; `false`, writing nothing, when a shared folder
/// no longer holds `seen`: a folder has no lock, so the write is checked
/// against what was merged instead of erasing what someone else published.
fn publish(source: &Source, team_dir: &Path, outgoing: &Catalog, seen: Option<&str>) -> Result<bool, String> {
    match source.kind {
        Kind::Folder => {
            let file = Path::new(&source.source);
            let now = match std::fs::read_to_string(file) {
                Ok(text) => Some(text),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                Err(error) => return Err(format!("{}: {error}", file.display())),
            };
            if now.as_deref() != seen {
                return Ok(false);
            }
            // Never creates the folder: a share not mounted would get a
            // file of its own at the empty mount point.
            catalog::replace_file(file, &outgoing.to_toml()).map(|()| true)
        }
        Kind::Git => {
            let repo = team_dir.join("repo");
            catalog::write_atomically(&repo.join(REPO_FILE), &outgoing.to_toml())?;
            git(Some(&repo), &["add", REPO_FILE])?;
            let mut commit = vec!["commit", "--quiet", "-m", "Update the team catalog from Trinect"];
            if git(Some(&repo), &["config", "user.email"]).is_err() {
                commit.splice(0..0, ["-c", "user.name=Trinect", "-c", "user.email=trinect@localhost"]);
            }
            git(Some(&repo), &commit)?;
            git(Some(&repo), &["push", "--quiet"]).map(|_| true)
        }
        // `sync` never publishes a read-only team.
        Kind::Csv | Kind::Url | Kind::Command => Ok(false),
    }
}

/// Clones on the first sync; afterwards takes the remote branch as it is.
/// The clone only ever holds the last pushed commit, so a push refused
/// because someone pushed first is simply fetched again on the next sync.
fn pull(url: &str, repo: &Path) -> Result<(), String> {
    if !repo.join(".git").exists() {
        if repo.exists() {
            std::fs::remove_dir_all(repo).map_err(|error| format!("{}: {error}", repo.display()))?;
        }
        let target = repo.to_string_lossy();
        return git(None, &["clone", "--quiet", url, &target]).map(drop);
    }
    git(Some(repo), &["fetch", "--quiet"])?;
    // An empty remote has no branch yet: the file is created on the first
    // push.
    if git(Some(repo), &["rev-parse", "--verify", "--quiet", "@{u}"]).is_ok() {
        git(Some(repo), &["reset", "--hard", "--quiet", "@{u}"])?;
    }
    Ok(())
}

/// Runs the system `git`, never waiting for a password on the terminal.
fn git(repo: Option<&Path>, args: &[&str]) -> Result<String, String> {
    let mut command = Command::new("git");
    // The app has no console on Windows: git would open one of its own.
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(
        &mut command,
        windows_sys::Win32::System::Threading::CREATE_NO_WINDOW,
    );
    if let Some(repo) = repo {
        command.arg("-C").arg(repo);
    }
    let output = command.args(args).env("GIT_TERMINAL_PROMPT", "0").output().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            t!("team-git-missing")
        } else {
            format!("git: {error}")
        }
    })?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).trim().to_string());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let reason = stderr.lines().map(str::trim).rfind(|line| !line.is_empty()).unwrap_or("");
    Err(format!("git {}: {reason}", args.iter().find(|a| !a.starts_with('-')).unwrap_or(&"")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{Services, SshSettings};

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

    /// `sync`, then the files written as the interface writes them.
    fn sync_here(source: &Source, team_dir: &Path, local: &Catalog) -> Result<Synced, String> {
        let synced = sync(source, team_dir, local)?;
        store(team_dir, &synced);
        Ok(synced)
    }

    fn store(team_dir: &Path, synced: &Synced) {
        if synced.base.is_some() {
            synced.merge.merged.save(&local_path(team_dir)).unwrap();
        }
        save_base(team_dir, synced).unwrap();
    }

    #[test]
    fn a_sync_leaves_the_local_copy_to_the_interface() {
        let dir = temp("local-untouched");
        let file = dir.join("equipe.toml");
        let source = folder_team(&file);
        let team_dir = dir.join("state");
        cat(vec![conn("a", "Rede", 22)]).save(&file).unwrap();
        let first = sync_here(&source, &team_dir, &Catalog::default()).unwrap();
        // Renamed here while the sync below reads the team file.
        let mut renamed = first.merge.merged.clone();
        renamed.connections[0].name = "Caixa 1".into();
        renamed.save(&local_path(&team_dir)).unwrap();
        let base_before = std::fs::read_to_string(team_dir.join("base.toml")).unwrap();
        cat(vec![conn("a", "Rede", 22), conn("b", "Rede", 22)]).save(&file).unwrap();
        let synced = sync(&source, &team_dir, &first.merge.merged).unwrap();
        assert!(synced.merge.merged.get("b").is_some());
        assert_eq!(load_local(&team_dir).unwrap().get("a").unwrap().name, "Caixa 1");
        assert_eq!(std::fs::read_to_string(team_dir.join("base.toml")).unwrap(), base_before);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("trinect-team-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn three_way_merge_keeps_both_sides_and_flags_conflicts() {
        let base = cat(vec![
            conn("a", "Rede", 22),
            conn("b", "Rede", 22),
            conn("c", "Rede", 22),
            conn("d", "Rede", 22),
        ]);
        // Here: a edited, c edited, d deleted, e added.
        let local = cat(vec![
            Connection { favorite: true, ..conn("a", "Rede", 2201) },
            conn("b", "Rede", 22),
            conn("c", "Rede", 2203),
            conn("e", "Lab", 22),
        ]);
        // In the team: b edited, c edited differently, d kept, f added.
        let remote = cat(vec![
            conn("a", "Rede", 22),
            conn("b", "Rede", 2202),
            conn("c", "Rede", 2222),
            conn("d", "Rede", 22),
            conn("f", "Rede", 22),
        ]);
        let Merge { merged, conflicts } = merge(&base, &local, &remote, Mode::Rw);
        let port = |id: &str| merged.get(id).map(|c| c.ssh.port);
        assert_eq!(port("a"), Some(2201));
        assert!(merged.get("a").unwrap().favorite, "the favorite stays");
        assert_eq!(port("b"), Some(2202));
        assert_eq!(port("c"), Some(2203), "mine until the user decides");
        assert_eq!(port("d"), None, "deleted here, untouched there");
        assert_eq!((port("e"), port("f")), (Some(22), Some(22)));
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].theirs.as_ref().unwrap().ssh.port, 2222);
        assert_eq!(merged.folders, ["Lab", "Rede"]);
    }

    #[test]
    fn a_missing_local_copy_is_rebuilt_from_the_last_sync_and_deletes_nothing() {
        let shared = temp("local-missing-shared").join("catalog.toml");
        let team_dir = temp("local-missing");
        let source = Source {
            id: "n2".into(),
            name: "N2".into(),
            kind: Kind::Folder,
            source: shared.to_string_lossy().into_owned(),
            mode: Mode::Rw,
            synced: None,
            unloaded: false,
        };
        let team = cat(vec![conn("a", "Rede", 22), conn("b", "Rede", 22)]);
        team.save(&shared).unwrap();
        team.save(&team_dir.join("base.toml")).unwrap();
        let local = load_local(&team_dir).unwrap();
        assert_eq!(local.connections.len(), 2, "rebuilt from base.toml");
        let synced = sync_here(&source, &team_dir, &local).unwrap();
        assert!(!synced.published);
        assert_eq!(Catalog::load(&shared).unwrap().connections.len(), 2, "the team keeps its connections");
        std::fs::remove_dir_all(&team_dir).unwrap();
        std::fs::remove_dir_all(shared.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_favorite_alone_is_no_change_and_read_only_takes_the_team() {
        let base = cat(vec![conn("a", "Rede", 22)]);
        let local = cat(vec![Connection { favorite: true, last_used: Some(9), ..conn("a", "Rede", 2201) }]);
        let remote = cat(vec![conn("a", "Rede", 2222)]);
        let Merge { merged, conflicts } = merge(&base, &local, &remote, Mode::Ro);
        assert!(conflicts.is_empty());
        let a = merged.get("a").unwrap();
        assert_eq!((a.ssh.port, a.favorite, a.last_used), (2222, true, Some(9)));
        let favorite_only = cat(vec![Connection { favorite: true, ..conn("a", "Rede", 22) }]);
        let merge = merge(&base, &favorite_only, &base, Mode::Rw);
        assert!(merge.conflicts.is_empty() && merge.merged.get("a").unwrap().favorite);
    }

    #[test]
    fn attach_and_part_round_trip_under_the_team_prefix() {
        let mut app = cat(vec![conn("p", "Filiais", 22)]);
        let team = cat(vec![conn("t1", "Filial Norte", 22), conn("t2", "", 22)]);
        attach(&mut app, "n2", &team);
        assert_eq!(app.folders, ["@n2/Filial Norte", "@n2/Geral", "Filiais"]);
        assert_eq!(app.get("t1").unwrap().folder, "@n2/Filial Norte");
        let back = part(&app, "n2");
        assert_eq!(back.get("t2").unwrap().folder, "Geral");
        assert_eq!(back.connections.len(), 2);
        detach(&mut app, "n2");
        assert_eq!((app.connections.len(), app.folders.len()), (1, 1));
        assert_eq!(
            (team_id("@n2/Filial Norte"), inner_folder("@n2/Filial Norte/A")),
            (Some("n2"), "Filial Norte/A")
        );
    }

    #[test]
    fn written_team_file_has_no_password_nor_personal_fields() {
        let dir = temp("nopw");
        let file = dir.join("catalog.toml");
        std::fs::write(
            &file,
            "[[connection]]\nid = \"a\"\nname = \"Firewall\"\nhost = \"198.51.100.2\"\nfolder = \"Rede\"\npassword = \"s3cret-pw\"\n",
        )
        .unwrap();
        let source = Source {
            id: "infra".into(),
            name: "Infra".into(),
            kind: Kind::Folder,
            source: file.to_string_lossy().into(),
            mode: Mode::Rw,
            synced: None,
            unloaded: false,
        };
        let team_dir = dir.join("state");
        let first = sync_here(&source, &team_dir, &Catalog::default()).unwrap();
        assert_eq!((first.received, first.published), (1, false), "nothing of here to send yet");
        let mut local = first.merge.merged;
        local.connections[0].favorite = true;
        local.connections.push(Connection { last_used: Some(7), ..conn("b", "Rede", 22) });
        let second = sync_here(&source, &team_dir, &local).unwrap();
        assert!(second.published);
        let written = std::fs::read_to_string(&file).unwrap();
        for word in ["s3cret", "password", "favorite", "last_used"] {
            assert!(!written.contains(word), "{word} in {written}");
        }
        assert!(written.contains("Estação b"));
        assert!(load_local(&team_dir).unwrap().get("a").unwrap().favorite);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn read_only_folder_is_never_written() {
        let dir = temp("ro");
        let file = dir.join("catalog.toml");
        let shared_text = cat(vec![conn("a", "Rede", 22)]).to_toml();
        std::fs::write(&file, &shared_text).unwrap();
        let source = Source {
            id: "n2".into(),
            name: "N2".into(),
            kind: Kind::Folder,
            source: file.to_string_lossy().into(),
            mode: Mode::Ro,
            synced: None,
            unloaded: false,
        };
        let edited = cat(vec![conn("a", "Rede", 2201), conn("x", "Rede", 22)]);
        let synced = sync_here(&source, &dir.join("state"), &edited).unwrap();
        assert!(!synced.published);
        assert_eq!(synced.merge.merged.connections.len(), 1);
        assert_eq!(synced.merge.merged.get("a").unwrap().ssh.port, 22);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), shared_text);
        let missing = Source { source: dir.join("nada.toml").to_string_lossy().into(), ..source };
        assert!(sync(&missing, &dir.join("state2"), &Catalog::default()).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn folder_team(file: &Path) -> Source {
        Source {
            id: "n2".into(),
            name: "N2".into(),
            kind: Kind::Folder,
            source: file.to_string_lossy().into(),
            mode: Mode::Rw,
            synced: None,
            unloaded: false,
        }
    }

    #[test]
    fn an_editable_folder_gone_after_a_sync_is_an_error_and_deletes_nothing() {
        let dir = temp("unmounted");
        let mount = dir.join("rede");
        let file = mount.join("equipe.toml");
        std::fs::create_dir_all(&mount).unwrap();
        let source = folder_team(&file);
        let team_dir = dir.join("state");
        cat(vec![conn("a", "Rede", 22)]).save(&file).unwrap();
        let first = sync_here(&source, &team_dir, &Catalog::default()).unwrap();
        let local_text = std::fs::read_to_string(local_path(&team_dir)).unwrap();
        // The share is unmounted; a connection was made here meanwhile.
        std::fs::remove_dir_all(&mount).unwrap();
        let mut local = first.merge.merged;
        local.connections.push(conn("x", "Rede", 22));
        let error = sync_here(&source, &team_dir, &local).unwrap_err();
        assert!(error.contains(&t!("team-file-missing")), "{error}");
        assert!(!mount.exists(), "the mount point gets no file of its own");
        assert_eq!(std::fs::read_to_string(local_path(&team_dir)).unwrap(), local_text);
        assert_eq!(Catalog::load(&team_dir.join("base.toml")).unwrap().connections.len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_first_sync_of_an_editable_folder_creates_the_file() {
        let dir = temp("first-publish");
        let file = dir.join("equipe.toml");
        let synced =
            sync(&folder_team(&file), &dir.join("state"), &cat(vec![conn("x", "Rede", 22)])).unwrap();
        assert!(synced.published);
        assert!(Catalog::load(&file).unwrap().get("x").is_some());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_folder_written_by_someone_else_during_the_sync_is_merged_again() {
        let dir = temp("two-people");
        let file = dir.join("equipe.toml");
        let source = folder_team(&file);
        let team_dir = dir.join("state");
        cat(vec![conn("a", "Rede", 22)]).save(&file).unwrap();
        let first = sync_here(&source, &team_dir, &Catalog::default()).unwrap();
        let mut local = first.merge.merged;
        local.connections.push(conn("x", "Rede", 22));
        // B publishes `y` between this read and this write.
        let mut other = Some(cat(vec![conn("a", "Rede", 22), conn("y", "Rede", 22)]));
        let synced = sync_with(&source, &team_dir, &local, || {
            if let Some(theirs) = other.take() {
                theirs.save(&file).unwrap();
            }
        })
        .unwrap();
        store(&team_dir, &synced);
        assert!(synced.published && other.is_none());
        let shared = Catalog::load(&file).unwrap();
        assert!(shared.get("x").is_some() && shared.get("y").is_some(), "neither side is lost");
        assert!(load_local(&team_dir).unwrap().get("y").is_some());
        // The next sync here keeps `x`: it is in the file it merges with.
        let again = sync_here(&source, &team_dir, &synced.merge.merged).unwrap();
        assert!(again.merge.merged.get("x").is_some() && !again.published);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_sheet_updates_the_team_and_keeps_what_is_of_each_person() {
        let dir = temp("sheet");
        let file = dir.join("maquinas.csv");
        let source = Source { kind: Kind::Csv, mode: Mode::Rw, ..folder_team(&file) };
        assert!(source.read_only(), "a sheet is never written");
        let team_dir = dir.join("state");
        std::fs::write(
            &file,
            "Nome;Host;Grupo;Usuario\nPDV 1;192.0.2.10;Loja 1;op\nPDV 2;192.0.2.11;Loja 1;op\n",
        )
        .unwrap();
        let first = sync_here(&source, &team_dir, &Catalog::default()).unwrap();
        assert_eq!(first.merge.merged.connections.len(), 2);
        let id = first.merge.merged.connections.iter().find(|c| c.host == "192.0.2.10").unwrap().id.clone();
        let mut local = first.merge.merged.clone();
        local.connections.iter_mut().find(|c| c.id == id).unwrap().favorite = true;
        // The inventory renames PDV 1 and drops PDV 2.
        std::fs::write(&file, "Nome;Host;Grupo;Usuario\nCaixa 1;192.0.2.10;Loja 1;op\n").unwrap();
        let second = sync_here(&source, &team_dir, &local).unwrap();
        let merged = &second.merge.merged;
        assert_eq!(merged.connections.len(), 1);
        let kept = merged.get(&id).expect("same row, same id");
        assert_eq!((kept.name.as_str(), kept.favorite, kept.folder.as_str()), ("Caixa 1", true, "Loja 1"));
        assert!(!second.published);
        assert_eq!(std::fs::read_to_string(&file).unwrap().lines().count(), 2, "the sheet is not written");
        std::fs::write(&file, "Nome;Obs\nPDV;x\n").unwrap();
        let error = sync_here(&source, &team_dir, &local).unwrap_err();
        assert!(error.contains(&t!("team-csv-no-host")), "{error}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_json_list_reads_as_a_sheet_of_its_keys() {
        let text = r#"{"machines": [
            {"name": "PDV 1", "host": "192.0.2.10", "group": "Loja 1", "port": 2222, "tags": ["pdv", "loja"]},
            {"host": "192.0.2.11", "group": "Loja 1", "obs": null}
        ]}"#;
        let table = json_table(text).unwrap();
        // The keys of each object in name order, then the new ones of the
        // next objects.
        assert_eq!(table.head, ["group", "host", "name", "port", "tags", "obs"]);
        assert_eq!(table.rows[0][3], "2222");
        assert_eq!(table.rows[0][4], "pdv loja");
        assert_eq!(table.rows[1][2], "", "a missing key is an empty cell");
        let sheet = sheet_text(text).unwrap();
        assert_eq!(sheet.connections.len(), 2);
        assert_eq!(sheet.connections[0].folder, "Loja 1");
        // A bare list too, and CSV when the text is not JSON.
        assert_eq!(sheet_text(r#"[{"ip": "192.0.2.5"}]"#).unwrap().connections[0].host, "192.0.2.5");
        assert_eq!(sheet_text("host;nome\n192.0.2.6;x\n").unwrap().connections[0].host, "192.0.2.6");
        assert_eq!(json_table(r#"{"other": 1}"#).unwrap_err(), t!("team-json-no-list"));
        assert!(json_table("[1, 2").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_command_team_reads_what_the_command_prints() {
        let dir = temp("command");
        let team_dir = dir.join("state");
        let list = dir.join("list.json");
        std::fs::write(&list, r#"[{"name": "web", "host": "192.0.2.20"}]"#).unwrap();
        let source = Source {
            kind: Kind::Command,
            source: format!("cat '{}'", list.display()),
            ..folder_team(&dir.join("unused.toml"))
        };
        assert!(source.read_only());
        let synced = sync_here(&source, &team_dir, &Catalog::default()).unwrap();
        assert_eq!(synced.merge.merged.connections[0].host, "192.0.2.20");
        assert!(!synced.published);

        let failing = Source { source: "echo nada >&2; exit 3".into(), ..source.clone() };
        let error = sync_here(&failing, &team_dir, &Catalog::default()).unwrap_err();
        assert!(error.contains('3') && error.contains("nada"), "{error}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_url_team_reads_the_list_served_there() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 1024];
            let _ = stream.read(&mut request).unwrap();
            let body = "Nome,Host\nweb,192.0.2.30\n";
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(reply.as_bytes()).unwrap();
        });
        let dir = temp("url");
        let source = Source {
            kind: Kind::Url,
            source: format!("http://{address}/maquinas.csv"),
            ..folder_team(&dir.join("unused.toml"))
        };
        let synced = sync_here(&source, &dir.join("state"), &Catalog::default()).unwrap();
        server.join().unwrap();
        assert_eq!(synced.merge.merged.connections[0].host, "192.0.2.30");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_preview_names_what_enters_changes_and_leaves() {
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

    fn sh(dir: &Path, args: &[&str]) {
        let status = Command::new("git").arg("-C").arg(dir).args(args).status().unwrap();
        assert!(status.success(), "git {args:?}");
    }

    /// Two people on one local bare repository: what one pushes, the other
    /// receives; a conflict holds the push until it is settled.
    #[test]
    fn git_team_round_trip_between_two_people() {
        let dir = temp("git");
        let remote = dir.join("remote.git");
        sh(&dir, &["init", "--quiet", "--bare", "-b", "main", remote.to_str().unwrap()]);
        let seed = dir.join("seed");
        sh(&dir, &["clone", "--quiet", remote.to_str().unwrap(), seed.to_str().unwrap()]);
        std::fs::write(seed.join(REPO_FILE), cat(vec![conn("a", "Rede", 22)]).to_toml()).unwrap();
        sh(&seed, &["add", REPO_FILE]);
        sh(&seed, &["-c", "user.name=t", "-c", "user.email=t@localhost", "commit", "--quiet", "-m", "seed"]);
        sh(&seed, &["push", "--quiet", "origin", "main"]);
        let source = Source {
            id: "g".into(),
            name: "Git".into(),
            kind: Kind::Git,
            source: remote.to_string_lossy().into(),
            mode: Mode::Rw,
            synced: None,
            unloaded: false,
        };
        let (ana, bia) = (dir.join("ana"), dir.join("bia"));
        let ana_copy = sync_here(&source, &ana, &Catalog::default()).unwrap().merge.merged;
        let bia_copy = sync_here(&source, &bia, &Catalog::default()).unwrap().merge.merged;
        assert_eq!(ana_copy.connections.len(), 1);
        // Ana changes the port and pushes.
        let mut ana_edit = ana_copy.clone();
        ana_edit.connections[0].ssh.port = 2201;
        assert!(sync_here(&source, &ana, &ana_edit).unwrap().published);
        // Bia changes it too: conflict, nothing pushed.
        let mut bia_edit = bia_copy.clone();
        bia_edit.connections[0].ssh.port = 2202;
        let held = sync_here(&source, &bia, &bia_edit).unwrap();
        assert_eq!((held.merge.conflicts.len(), held.published), (1, false));
        // She keeps hers: settled, then synced again it is pushed.
        settle(&bia, &held.merge.conflicts).unwrap();
        let pushed = sync_here(&source, &bia, &held.merge.merged).unwrap();
        assert!(pushed.published && pushed.merge.conflicts.is_empty());
        let ana_after = sync_here(&source, &ana, &ana_edit).unwrap();
        assert_eq!(ana_after.merge.merged.get("a").unwrap().ssh.port, 2202);
        assert_eq!(ana_after.received, 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
