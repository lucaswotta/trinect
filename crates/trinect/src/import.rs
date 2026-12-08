//! Connections read from other programs: `~/.ssh/config`, Remmina,
//! mRemoteNG, PuTTY, MobaXterm and CSV. Nothing is written before
//! `apply`; passwords are never read, they are asked when connecting.

use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};

use crate::catalog::{self, Catalog, Connection, DEFAULT_SSH_PORT, DEFAULT_VNC_PORT, Services};
use crate::i18n::t;
use crate::team;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    SshConfig,
    Remmina,
    MRemoteNg,
    Putty,
    MobaXterm,
    Csv,
}

impl Source {
    pub const ALL: [Source; 6] = [
        Source::SshConfig,
        Source::Remmina,
        Source::MRemoteNg,
        Source::Putty,
        Source::MobaXterm,
        Source::Csv,
    ];

    /// Where the program keeps its connections.
    pub fn default_path(self) -> PathBuf {
        let home = std::env::home_dir().unwrap_or_default();
        let appdata = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| home.clone());
        match self {
            Source::SshConfig => home.join(".ssh").join("config"),
            Source::Remmina => home.join(".local").join("share").join("remmina"),
            Source::MRemoteNg => appdata.join("mRemoteNG").join("confCons.xml"),
            Source::Putty => home.join(".putty").join("sessions"),
            Source::MobaXterm => appdata.join("MobaXterm").join("MobaXterm.ini"),
            Source::Csv => home.join("maquinas.csv"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Protocol {
    Ssh,
    Vnc,
    /// Not opened by the app; the name as the source writes it ("RDP").
    Unsupported(String),
    /// `Host *` of `~/.ssh/config`.
    Wildcard,
    /// "Default Settings" of PuTTY.
    Defaults,
}

/// One connection as the source has it; SSH and VNC of one machine are
/// two entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub host: String,
    pub port: Option<u16>,
    pub protocol: Protocol,
    pub user: String,
    /// Folder in the source, "Salas/Sala 204".
    pub group: String,
    pub tags: Vec<String>,
    pub key_file: Option<PathBuf>,
}

impl Entry {
    fn new(name: &str, host: &str, protocol: Protocol) -> Self {
        Self {
            name: name.trim().to_string(),
            host: host.trim().to_string(),
            port: None,
            protocol,
            user: String::new(),
            group: String::new(),
            tags: Vec::new(),
            key_file: None,
        }
    }
}

/// Reads the file or folder of `source`; CSV goes through `read_csv`.
pub fn read(source: Source, path: &Path) -> Result<Vec<Entry>, String> {
    let text = read_text;
    match source {
        Source::SshConfig => Ok(parse_ssh_config(&text(path)?)),
        Source::MRemoteNg => {
            let text = text(path)?;
            // With full file encryption the nodes are one base64 block.
            if text.contains("FullFileEncryption=\"true\"") {
                return Err(t!("import-mremoteng-encrypted"));
            }
            Ok(parse_mremoteng(&text))
        }
        Source::MobaXterm => Ok(parse_mobaxterm(&text(path)?)),
        Source::Csv => {
            let table = parse_csv(&text(path)?);
            let fields: Vec<Field> = table.head.iter().map(|name| guess_field(name)).collect();
            Ok(csv_entries(&table, &fields))
        }
        Source::Remmina if path.is_dir() => files(path, Some("remmina"))?
            .iter()
            .map(|file| Ok(parse_remmina(&text(file)?)))
            .collect::<Result<Vec<_>, _>>()
            .map(|lists| lists.concat()),
        Source::Remmina => Ok(parse_remmina(&text(path)?)),
        Source::Putty if path.is_dir() => files(path, None)?
            .iter()
            .map(|file| {
                let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
                Ok(parse_putty_session(&name, &text(file)?))
            })
            .collect(),
        Source::Putty => Ok(parse_putty_reg(&text(path)?)),
    }
}

/// Files of `dir`, sorted, with the extension when given.
fn files(dir: &Path, extension: Option<&str>) -> Result<Vec<PathBuf>, String> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|error| format!("{}: {error}", dir.display()))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.is_file())
        .filter(|path| extension.is_none_or(|ext| path.extension().is_some_and(|found| found == ext)))
        .collect();
    found.sort();
    Ok(found)
}

pub fn read_csv(path: &Path) -> Result<CsvTable, String> {
    read_text(path).map(|text| parse_csv(&text))
}

/// UTF-8, UTF-16 LE with its mark, as `reg export` writes, or else
/// Windows-1252, the code page Excel in Portuguese saves "CSV" in and
/// MobaXterm writes its ini with.
fn read_text(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    if let Some(rest) = bytes.strip_prefix(&[0xff, 0xfe]) {
        let units: Vec<u16> = rest.as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
        return Ok(String::from_utf16_lossy(&units));
    }
    Ok(String::from_utf8(bytes).unwrap_or_else(|error| windows_1252(error.as_bytes())))
}

/// 0x80 to 0x9F of Windows-1252; the five bytes it leaves unassigned keep
/// their Latin-1 control, as browsers decode them.
const WINDOWS_1252_HIGH: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}',
    '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
];

fn windows_1252(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&byte| match byte {
            0x80..=0x9f => WINDOWS_1252_HIGH[usize::from(byte - 0x80)],
            _ => char::from(byte),
        })
        .collect()
}

fn split_host_port(text: &str) -> (String, Option<u16>) {
    let text = text.trim();
    match text.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') => match port.parse() {
            Ok(port) => (host.to_string(), Some(port)),
            Err(_) => (text.to_string(), None),
        },
        _ => (text.to_string(), None),
    }
}

/// `Host` blocks; `Match` blocks and `Include` are skipped.
pub fn parse_ssh_config(text: &str) -> Vec<Entry> {
    let mut entries: Vec<Entry> = Vec::new();
    let mut current: Vec<usize> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, value) = match line.split_once(|c: char| c.is_whitespace() || c == '=') {
            Some((key, value)) => {
                (key.to_ascii_lowercase(), value.trim_start_matches([' ', '\t', '=']).trim())
            }
            None => continue,
        };
        let value = value.trim_matches('"');
        match key.as_str() {
            "host" => {
                current = Vec::new();
                for alias in value.split_whitespace() {
                    let protocol =
                        if alias.contains(['*', '?', '!']) { Protocol::Wildcard } else { Protocol::Ssh };
                    current.push(entries.len());
                    entries.push(Entry::new(alias, alias, protocol));
                }
            }
            "match" => current = Vec::new(),
            _ => {
                for &index in &current {
                    let entry = &mut entries[index];
                    // The first value wins, as in ssh.
                    match key.as_str() {
                        "hostname" if entry.host == entry.name => entry.host = value.to_string(),
                        "user" if entry.user.is_empty() => entry.user = value.to_string(),
                        "port" if entry.port.is_none() => entry.port = value.parse().ok(),
                        "identityfile" if entry.key_file.is_none() => {
                            entry.key_file = Some(PathBuf::from(value))
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    entries
}

fn ini_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines().find_map(|line| {
        let (name, value) = line.split_once('=')?;
        name.trim().eq_ignore_ascii_case(key).then_some(value.trim())
    })
}

/// One `.remmina` file: `[remmina]` with `name`, `server`, `protocol`.
pub fn parse_remmina(text: &str) -> Vec<Entry> {
    let value = |key| ini_value(text, key).unwrap_or_default();
    let (host, port) = split_host_port(value("server"));
    let name = if value("name").is_empty() { host.as_str() } else { value("name") };
    let protocol = match value("protocol").to_ascii_uppercase().as_str() {
        "SSH" | "SFTP" => Protocol::Ssh,
        "VNC" => Protocol::Vnc,
        other => Protocol::Unsupported(other.to_string()),
    };
    let mut entry = Entry::new(name, &host, protocol);
    entry.port = port;
    // Remmina before 1.4 named the SSH fields with an `ssh_` prefix.
    entry.user =
        if value("username").is_empty() { value("ssh_username") } else { value("username") }.to_string();
    entry.key_file = Some(value("ssh_privatekey")).filter(|key| !key.is_empty()).map(PathBuf::from);
    entry.group = value("group").to_string();
    if host.is_empty() {
        return Vec::new();
    }
    vec![entry]
}

fn xml_unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// Attributes of one tag, `Name="x" Port="22"`.
fn xml_attributes(tag: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut rest = tag;
    while let Some(eq) = rest.find("=\"") {
        let name = rest[..eq].rsplit(|c: char| c.is_whitespace()).next().unwrap_or_default().to_string();
        let after = &rest[eq + 2..];
        let Some(end) = after.find('"') else { break };
        found.push((name, xml_unescape(&after[..end])));
        rest = &after[end + 1..];
    }
    found
}

/// `confCons.xml`: `Node` elements, containers give the group.
pub fn parse_mremoteng(text: &str) -> Vec<Entry> {
    let mut entries = Vec::new();
    let mut groups: Vec<String> = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        let Some(end) = rest[start..].find('>') else { break };
        let tag = &rest[start + 1..start + end];
        rest = &rest[start + end + 1..];
        if tag.starts_with("/Node") {
            groups.pop();
            continue;
        }
        if !tag.starts_with("Node ") {
            continue;
        }
        let closed = tag.ends_with('/');
        let attributes = xml_attributes(tag);
        let get = |key: &str| {
            attributes
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(key))
                .map_or("", |(_, value)| value.as_str())
        };
        if get("Type") == "Container" {
            if !closed {
                groups.push(get("Name").to_string());
            }
            continue;
        }
        let protocol = match get("Protocol").to_ascii_uppercase().as_str() {
            "SSH1" | "SSH2" => Protocol::Ssh,
            "VNC" => Protocol::Vnc,
            other => Protocol::Unsupported(other.to_string()),
        };
        let mut entry = Entry::new(get("Name"), get("Hostname"), protocol);
        entry.port = get("Port").parse().ok();
        entry.user = get("Username").to_string();
        entry.group = groups.join("/");
        entries.push(entry);
        if !closed {
            groups.push(String::new());
        }
    }
    entries
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && let Some(byte) =
                text.get(index + 1..index + 3).and_then(|hex| u8::from_str_radix(hex, 16).ok())
        {
            decoded.push(byte);
            index += 3;
            continue;
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

fn putty_entry(encoded_name: &str, value: impl Fn(&str) -> Option<String>) -> Entry {
    let name = percent_decode(encoded_name);
    if encoded_name == "Default%20Settings" {
        return Entry::new(&name, "", Protocol::Defaults);
    }
    let address = value("HostName").unwrap_or_default();
    let (user, host) = match address.split_once('@') {
        Some((user, host)) => (user.to_string(), host.to_string()),
        None => (value("UserName").unwrap_or_default(), address),
    };
    let protocol = match value("Protocol").unwrap_or_else(|| "ssh".into()).as_str() {
        "ssh" => Protocol::Ssh,
        "serial" => Protocol::Unsupported("Serial".into()),
        other => Protocol::Unsupported(other.to_string()),
    };
    let mut entry = Entry::new(&name, &host, protocol);
    entry.user = user;
    entry.port = value("PortNumber").and_then(|port| port.parse().ok());
    entry
}

/// A file of `~/.putty/sessions`, named after the session.
pub fn parse_putty_session(file_name: &str, text: &str) -> Entry {
    putty_entry(file_name, |key| ini_value(text, key).map(str::to_string))
}

/// `reg export HKCU\Software\SimonTatham\PuTTY\Sessions`, as PuTTY keeps
/// the sessions in the registry on Windows.
pub fn parse_putty_reg(text: &str) -> Vec<Entry> {
    let text = text.replace('\0', "");
    let mut entries = Vec::new();
    for block in text.split("\n[").skip(1) {
        let Some((key, body)) = block.split_once(']') else { continue };
        let Some(name) = key.rsplit_once("\\Sessions\\").map(|(_, name)| name) else { continue };
        let value = |wanted: &str| {
            body.lines().find_map(|line| {
                let (name, value) = line.trim().split_once('=')?;
                if name.trim_matches('"') != wanted {
                    return None;
                }
                match value.strip_prefix("dword:") {
                    Some(hex) => u32::from_str_radix(hex.trim(), 16).ok().map(|number| number.to_string()),
                    None => Some(value.trim().trim_matches('"').to_string()),
                }
            })
        };
        entries.push(putty_entry(name, value));
    }
    entries
}

/// `MobaXterm.ini` or `.mxtsessions`: `[Bookmarks*]` sections with
/// `SubRep=` as the group and `Name=#109#0%host%port%user%...`, where
/// `109` is the icon (the user may change it) and `0` the session type.
pub fn parse_mobaxterm(text: &str) -> Vec<Entry> {
    let mut entries = Vec::new();
    let mut group = String::new();
    let mut in_bookmarks = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_bookmarks = line.to_ascii_lowercase().starts_with("[bookmarks");
            group.clear();
            continue;
        }
        let Some((name, value)) = line.split_once('=') else { continue };
        if !in_bookmarks || name == "ImgNum" {
            continue;
        }
        if name == "SubRep" {
            group = value.replace('\\', "/");
            continue;
        }
        let Some(rest) = value.strip_prefix('#') else { continue };
        let fields: Vec<&str> = rest.split('%').collect();
        let kind = fields[0].split('#').nth(1).unwrap_or_default();
        // Position of the session type in MobaXterm's session dialog.
        let protocol = match kind {
            "0" => Protocol::Ssh,
            "5" => Protocol::Vnc,
            "1" => Protocol::Unsupported("Telnet".into()),
            "4" => Protocol::Unsupported("RDP".into()),
            "6" => Protocol::Unsupported("FTP".into()),
            "7" => Protocol::Unsupported("SFTP".into()),
            "8" => Protocol::Unsupported("Serial".into()),
            other => Protocol::Unsupported(format!("#{other}")),
        };
        let mut entry = Entry::new(name, fields.get(1).copied().unwrap_or_default(), protocol);
        entry.port = fields.get(2).and_then(|port| port.parse().ok());
        entry.user = fields.get(3).copied().unwrap_or_default().to_string();
        entry.group = group.clone();
        entries.push(entry);
    }
    entries
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CsvTable {
    pub separator: char,
    pub head: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

/// The separator is the one of `;`, `,` and tab found most in the first
/// line; quoted fields may hold it and line breaks, as RFC 4180 allows,
/// so a notes column exported from a sheet stays in its row.
pub fn parse_csv(text: &str) -> CsvTable {
    let text = text.trim_start_matches('\u{feff}');
    let first = text.lines().next().unwrap_or_default();
    let separator = [';', ',', '\t'].into_iter().max_by_key(|&c| first.matches(c).count()).unwrap_or(';');
    let mut records = split_csv(text, separator).into_iter();
    let head = records.next().unwrap_or_default();
    CsvTable { separator, head, rows: records.collect() }
}

/// The records of `text`, blank lines left out.
fn split_csv(text: &str, separator: char) -> Vec<Vec<String>> {
    let mut records = Vec::new();
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    let mut end_record = |fields: &mut Vec<String>, field: &mut String| {
        fields.push(std::mem::take(field).trim().to_string());
        let record = std::mem::take(fields);
        if record.iter().any(|field| !field.is_empty()) || record.len() > 1 {
            records.push(record);
        }
    };
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            '"' if quoted => quoted = false,
            // A quote opens a quoted field only at its start, as in RFC 4180:
            // a stray one inside a field would swallow the rest of the file
            // as one field.
            '"' if field.trim().is_empty() => {
                field.clear();
                quoted = true;
            }
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' if !quoted => end_record(&mut fields, &mut field),
            c if c == separator && !quoted => fields.push(std::mem::take(&mut field).trim().to_string()),
            c => field.push(c),
        }
    }
    if !field.is_empty() || !fields.is_empty() {
        end_record(&mut fields, &mut field);
    }
    records
}

/// What a CSV column holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Ignore,
    Name,
    Host,
    Port,
    User,
    Group,
    Tags,
    Services,
}

impl Field {
    pub const ALL: [Field; 8] = [
        Field::Ignore,
        Field::Name,
        Field::Host,
        Field::Port,
        Field::User,
        Field::Group,
        Field::Tags,
        Field::Services,
    ];
}

/// Header names in Portuguese and English, as the template and common
/// spreadsheets write them.
pub fn guess_field(header: &str) -> Field {
    // Accents folded, so "Usuário" and "Usuario" match.
    let header: String = header
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' => 'a',
            'é' | 'ê' => 'e',
            'í' => 'i',
            'ó' | 'ô' | 'õ' => 'o',
            'ú' => 'u',
            'ç' => 'c',
            other => other,
        })
        .collect();
    let has = |words: &[&str]| words.iter().any(|word| header.contains(word));
    if has(&["porta", "port"]) {
        Field::Port
    } else if has(&["host", "ip", "endereco", "address", "servidor"]) {
        Field::Host
    } else if has(&["usuario", "user", "login"]) {
        Field::User
    } else if has(&["grupo", "group", "pasta", "folder", "unidade"]) {
        Field::Group
    } else if has(&["tag", "etiqueta"]) {
        Field::Tags
    } else if has(&["servico", "service", "acesso", "protocol"]) {
        Field::Services
    } else if has(&["nome", "name", "descricao", "description"]) {
        Field::Name
    } else {
        Field::Ignore
    }
}

/// The template offered to download.
pub const CSV_TEMPLATE: &str = "nome;host;porta;usuario;grupo;tags;servicos
";

/// One SSH and one VNC entry per row, as the services column says; SSH
/// when the column is missing or empty. The port column is the SSH port.
pub fn csv_entries(table: &CsvTable, fields: &[Field]) -> Vec<Entry> {
    let mut entries = Vec::new();
    for row in &table.rows {
        let value = |wanted: Field| {
            fields
                .iter()
                .position(|&field| field == wanted)
                .and_then(|index| row.get(index))
                .map_or("", |v| v.trim())
        };
        if value(Field::Host).is_empty() {
            continue;
        }
        let name = if value(Field::Name).is_empty() { value(Field::Host) } else { value(Field::Name) };
        let services = value(Field::Services).to_ascii_uppercase();
        let ssh = services.is_empty() || services.contains("SSH") || services.contains("SFTP");
        let vnc = services.contains("VNC");
        let mut base = Entry::new(name, value(Field::Host), Protocol::Ssh);
        base.user = value(Field::User).to_string();
        base.group = value(Field::Group).to_string();
        base.tags = catalog::parse_tags(value(Field::Tags));
        if ssh {
            let mut entry = base.clone();
            entry.port = value(Field::Port).parse().ok();
            entries.push(entry);
        }
        if vnc {
            entries.push(Entry { protocol: Protocol::Vnc, ..base });
        }
    }
    entries
}

/// A connection to create, from one or more entries of the same machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    pub host: String,
    pub user: String,
    pub group: String,
    pub tags: Vec<String>,
    pub key_file: Option<PathBuf>,
    pub services: Services,
    pub ssh_port: u16,
    pub vnc_port: u16,
    /// SSH and VNC entries became this one connection.
    pub merged: bool,
    /// Id of the connection with the same host and port.
    pub duplicate: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ignored {
    pub name: String,
    pub protocol: Protocol,
}

/// Joins SSH and VNC of the same host and group, sets aside what the app
/// does not open and marks the duplicates by host and port.
pub fn plan(entries: &[Entry], catalog: &Catalog) -> (Vec<Row>, Vec<Ignored>) {
    let mut rows: Vec<Row> = Vec::new();
    let mut ignored = Vec::new();
    for entry in entries {
        if !matches!(entry.protocol, Protocol::Ssh | Protocol::Vnc) || entry.host.is_empty() {
            ignored.push(Ignored { name: entry.name.clone(), protocol: entry.protocol.clone() });
            continue;
        }
        let index = match rows.iter().position(|row| row.host == entry.host && row.group == entry.group) {
            Some(index) => {
                rows[index].merged = true;
                index
            }
            None => {
                rows.push(Row {
                    name: entry.name.clone(),
                    host: entry.host.clone(),
                    user: String::new(),
                    group: entry.group.clone(),
                    tags: entry.tags.clone(),
                    key_file: None,
                    services: Services { sftp: false, vnc: false, ssh: false },
                    ssh_port: DEFAULT_SSH_PORT,
                    vnc_port: DEFAULT_VNC_PORT,
                    merged: false,
                    duplicate: None,
                });
                rows.len() - 1
            }
        };
        let row = &mut rows[index];
        if entry.protocol == Protocol::Ssh {
            row.services.ssh = true;
            row.services.sftp = true;
            row.ssh_port = entry.port.unwrap_or(DEFAULT_SSH_PORT);
        } else {
            row.services.vnc = true;
            row.vnc_port = entry.port.unwrap_or(DEFAULT_VNC_PORT);
        }
        if !entry.user.is_empty() {
            row.user = entry.user.clone();
        }
        if entry.key_file.is_some() {
            row.key_file = entry.key_file.clone();
        }
    }
    for row in &mut rows {
        row.duplicate = duplicate_of(catalog, &row.host, row.services, row.ssh_port, row.vnc_port);
    }
    (rows, ignored)
}

/// A connection that already reaches the same host on the same SSH or
/// VNC port.
pub fn duplicate_of(
    catalog: &Catalog,
    host: &str,
    services: Services,
    ssh_port: u16,
    vnc_port: u16,
) -> Option<String> {
    catalog
        .connections
        .iter()
        .find(|current| {
            current.host.eq_ignore_ascii_case(host)
                && ((services.uses_ssh_login()
                    && current.services.uses_ssh_login()
                    && current.ssh.port == ssh_port)
                    || (services.vnc && current.services.vnc && current.vnc.port == vnc_port))
        })
        .map(|current| current.id.clone())
}

/// A group of the source lands inside `destination`; an existing group
/// with the same last name is reused when it is of the same place
/// (personal, or the team of `destination`): a team group picked that way
/// would send the connection to the team, or lose it at a read-only sync.
pub fn target_group(catalog: &Catalog, destination: &str, origin: &str) -> String {
    let origin = catalog::clean_folder(origin);
    if origin.is_empty() {
        return destination.to_string();
    }
    let full = catalog::clean_folder(&format!("{destination}/{origin}"));
    if catalog.folders.contains(&full) {
        return full;
    }
    let last = origin.rsplit('/').next().unwrap_or_default();
    let place = team::team_id(destination);
    catalog
        .folders
        .iter()
        .find(|folder| team::team_id(folder) == place && folder.rsplit('/').next() == Some(last))
        .cloned()
        .unwrap_or(full)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnDuplicate {
    Skip,
    Update,
    Copy,
}

/// Whether "Update" may change the connection `row` duplicates: one of a
/// read-only team takes the team file back at the next sync.
pub fn updatable(catalog: &Catalog, row: &Row) -> bool {
    !row.duplicate.as_deref().and_then(|id| catalog.get(id)).is_some_and(|c| catalog.read_only(&c.folder))
}

/// The choice for a duplicate row as applied: "Update" of a connection
/// that cannot change skips the row.
pub fn effective(catalog: &Catalog, row: &Row, how: OnDuplicate) -> OnDuplicate {
    if how == OnDuplicate::Update && !updatable(catalog, row) { OnDuplicate::Skip } else { how }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    pub added: usize,
    pub updated: usize,
    pub skipped: usize,
    /// Groups that received a new connection, in order.
    pub groups: Vec<String>,
}

/// Texts the caller translates.
pub struct Labels<'a> {
    /// "{name} (importada)": the name of a copy.
    pub copy_name: &'a dyn Fn(&str) -> String,
    /// "Importada do Remmina.": the notes of a new connection.
    pub notes: &'a str,
}

/// Writes the rows picked; `choices[i]` is `(picked, on_duplicate)` of
/// `rows[i]`.
pub fn apply(
    catalog: &mut Catalog,
    rows: &[Row],
    choices: &[(bool, OnDuplicate)],
    destination: &str,
    labels: &Labels,
) -> Outcome {
    let mut outcome = Outcome::default();
    for (row, &(picked, on_duplicate)) in rows.iter().zip(choices) {
        let how = match &row.duplicate {
            _ if !picked => OnDuplicate::Skip,
            Some(_) => effective(catalog, row, on_duplicate),
            None => OnDuplicate::Copy,
        };
        if how == OnDuplicate::Skip {
            outcome.skipped += 1;
            continue;
        }
        let existing =
            row.duplicate.as_ref().and_then(|id| catalog.connections.iter_mut().find(|c| &c.id == id));
        if let (OnDuplicate::Update, Some(current)) = (how, existing) {
            fill(current, row);
            outcome.updated += 1;
            continue;
        }
        let mut connection = Connection::new();
        connection.name =
            if row.duplicate.is_some() { (labels.copy_name)(&row.name) } else { row.name.clone() };
        connection.folder = target_group(catalog, destination, &row.group);
        connection.tags = row.tags.clone();
        connection.notes = labels.notes.to_string();
        // Imported in bulk into a group, it follows the group credentials,
        // as a connection made in the editor does.
        connection.inherit = !connection.folder.is_empty();
        fill(&mut connection, row);
        if !outcome.groups.contains(&connection.folder) {
            outcome.groups.push(connection.folder.clone());
        }
        if !catalog.folders.contains(&connection.folder) && !connection.folder.is_empty() {
            catalog.folders.push(connection.folder.clone());
        }
        catalog.connections.push(connection);
        outcome.added += 1;
    }
    catalog.normalize();
    outcome
}

/// A new connection with the address, services and login of `row`.
pub fn row_connection(row: &Row) -> Connection {
    let mut connection = Connection::new();
    connection.name = row.name.clone();
    connection.tags = row.tags.clone();
    fill(&mut connection, row);
    connection
}

fn fill(connection: &mut Connection, row: &Row) {
    connection.host = row.host.clone();
    connection.services = row.services;
    connection.ssh.port = row.ssh_port;
    connection.vnc.port = row.vnc_port;
    connection.vnc.tunnel = row.services.uses_ssh_login() && row.services.vnc;
    if !row.user.is_empty() {
        connection.ssh.user = row.user.clone();
    }
    if row.key_file.is_some() {
        connection.ssh.key_file = row.key_file.clone();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeError {
    /// Not two IPv4 addresses of the same /24.
    Network,
    Order,
    TooMany,
}

/// Every address from `from` to `to`, both in the same /24, at most 254.
pub fn ip_range(from: &str, to: &str) -> Result<Vec<Ipv4Addr>, RangeError> {
    let (Ok(first), Ok(last)) = (from.trim().parse::<Ipv4Addr>(), to.trim().parse::<Ipv4Addr>()) else {
        return Err(RangeError::Network);
    };
    let (a, b) = (first.octets(), last.octets());
    if a[..3] != b[..3] {
        return Err(RangeError::Network);
    }
    if b[3] < a[3] {
        return Err(RangeError::Order);
    }
    if b[3] - a[3] >= 254 {
        return Err(RangeError::TooMany);
    }
    Ok((a[3]..=b[3]).map(|last| Ipv4Addr::new(a[0], a[1], a[2], last)).collect())
}

/// "servidor-{n}" with `{n}` counting from `start`, as typed: a start
/// with leading zeros ("01") keeps that many digits.
pub fn bulk_name(pattern: &str, start: &str, index: usize) -> String {
    let start = start.trim();
    let first: usize = start.parse().unwrap_or(1);
    let width = if start.len() > 1 && start.starts_with('0') { start.len() } else { 0 };
    pattern.replace("{n}", &format!("{:0width$}", first + index))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/import");

    fn fixture(name: &str) -> PathBuf {
        Path::new(FIXTURES).join(name)
    }

    fn summary(entries: &[Entry]) -> Vec<(String, String, Option<u16>, Protocol, String, String)> {
        entries
            .iter()
            .map(|e| {
                (e.name.clone(), e.host.clone(), e.port, e.protocol.clone(), e.user.clone(), e.group.clone())
            })
            .collect()
    }

    fn s(text: &str) -> String {
        text.to_string()
    }

    #[test]
    fn ssh_config_reads_hosts_and_marks_wildcards() {
        let entries = read(Source::SshConfig, &fixture("ssh_config")).unwrap();
        assert_eq!(
            summary(&entries),
            vec![
                (s("*"), s("*"), None, Protocol::Wildcard, s(""), s("")),
                (s("bastiao-sala117"), s("192.0.2.5"), Some(2222), Protocol::Ssh, s("suporte"), s("")),
                (s("backup-01"), s("198.51.100.50"), Some(22), Protocol::Ssh, s("backup"), s("")),
                (s("gw"), s("198.51.100.1"), Some(2200), Protocol::Ssh, s("admin"), s("")),
                (s("gw-escritorio"), s("198.51.100.1"), Some(2200), Protocol::Ssh, s("admin"), s("")),
            ]
        );
        assert_eq!(entries[1].key_file, Some(PathBuf::from("~/.ssh/id_ed25519")));
    }

    #[test]
    fn remmina_reads_a_folder_of_files() {
        let entries = read(Source::Remmina, &fixture("remmina")).unwrap();
        assert_eq!(
            summary(&entries),
            vec![
                (
                    s("Sala 117 - Estação 304"),
                    s("192.0.2.34"),
                    Some(22),
                    Protocol::Ssh,
                    s("operador"),
                    s("Sala 117")
                ),
                (
                    s("Sala 117 - Estação 304"),
                    s("192.0.2.34"),
                    Some(5900),
                    Protocol::Vnc,
                    s(""),
                    s("Sala 117")
                ),
                (
                    s("Financeiro"),
                    s("198.51.100.70"),
                    None,
                    Protocol::Unsupported(s("RDP")),
                    s(""),
                    s("Escritório")
                ),
            ]
        );
    }

    #[test]
    fn remmina_before_1_4_names_the_ssh_user_with_a_prefix() {
        let entries = parse_remmina(
            "[remmina]\nname=lab\nprotocol=SSH\nserver=192.0.2.9\nssh_username=ops\nssh_privatekey=/home/u/.ssh/id_ed25519\n",
        );
        assert_eq!(entries[0].user, "ops");
        assert_eq!(entries[0].key_file, Some(PathBuf::from("/home/u/.ssh/id_ed25519")));
    }

    #[test]
    fn mremoteng_fully_encrypted_file_is_an_error() {
        assert!(read(Source::MRemoteNg, &fixture("confCons-encrypted.xml")).is_err());
    }

    #[test]
    fn mremoteng_takes_groups_from_containers() {
        let entries = read(Source::MRemoteNg, &fixture("confCons.xml")).unwrap();
        assert_eq!(
            summary(&entries),
            vec![
                (
                    s("Estação 403"),
                    s("192.0.2.143"),
                    Some(22),
                    Protocol::Ssh,
                    s("operador"),
                    s("Salas/Sala 204")
                ),
                (s("Estação 403"), s("192.0.2.143"), Some(5900), Protocol::Vnc, s(""), s("Salas/Sala 204")),
                (
                    s("Backup & cópia"),
                    s("198.51.100.50"),
                    Some(22),
                    Protocol::Ssh,
                    s("backup"),
                    s("Servidores")
                ),
                (s("Switch"), s("198.51.100.3"), Some(23), Protocol::Unsupported(s("TELNET")), s(""), s("")),
            ]
        );
    }

    #[test]
    fn putty_reads_session_files_and_registry_export() {
        let mut entries = read(Source::Putty, &fixture("putty")).unwrap();
        entries.extend(read(Source::Putty, &fixture("putty.reg")).unwrap());
        assert_eq!(
            summary(&entries),
            vec![
                (s("Default Settings"), s(""), None, Protocol::Defaults, s(""), s("")),
                (s("nas backup"), s("198.51.100.41"), Some(2222), Protocol::Ssh, s("admin"), s("")),
                (
                    s("relogio"),
                    s("198.51.100.90"),
                    Some(23),
                    Protocol::Unsupported(s("telnet")),
                    s(""),
                    s("")
                ),
                (s("Default Settings"), s(""), None, Protocol::Defaults, s(""), s("")),
                (s("estacao401"), s("192.0.2.141"), Some(22), Protocol::Ssh, s("operador"), s("")),
            ]
        );
    }

    #[test]
    fn mobaxterm_reads_bookmarks_with_subrep_groups() {
        let entries = read(Source::MobaXterm, &fixture("MobaXterm.ini")).unwrap();
        assert_eq!(
            summary(&entries),
            vec![
                (s("router"), s("192.0.2.1"), Some(23), Protocol::Unsupported(s("Telnet")), s(""), s("")),
                (s("web-01"), s("192.0.2.20"), Some(22), Protocol::Ssh, s("deploy"), s("Lab/Rack A")),
                (s("web-01 tela"), s("192.0.2.20"), Some(5900), Protocol::Vnc, s(""), s("Lab/Rack A")),
                // The icon 131 was changed by the user; the type 0 still says SSH.
                (s("db-01"), s("192.0.2.21"), Some(2222), Protocol::Ssh, s("postgres"), s("Lab/Rack A")),
                (
                    s("Financeiro"),
                    s("198.51.100.72"),
                    Some(3389),
                    Protocol::Unsupported(s("RDP")),
                    s(""),
                    s("Infra")
                ),
            ]
        );
    }

    #[test]
    fn csv_detects_separator_guesses_columns_and_splits_services() {
        let table = read_csv(&fixture("maquinas.csv")).unwrap();
        assert_eq!(table.separator, ';');
        let fields: Vec<Field> = table.head.iter().map(|name| guess_field(name)).collect();
        assert_eq!(
            fields,
            vec![
                Field::Name,
                Field::Host,
                Field::Port,
                Field::User,
                Field::Group,
                Field::Tags,
                Field::Services
            ]
        );
        let entries = csv_entries(&table, &fields);
        assert_eq!(
            summary(&entries),
            vec![
                (s("Estação 601"), s("192.0.2.221"), Some(22), Protocol::Ssh, s("operador"), s("Sala 301")),
                (s("Estação 601"), s("192.0.2.221"), None, Protocol::Vnc, s("operador"), s("Sala 301")),
                (s("Painel; recepção"), s("192.0.2.229"), None, Protocol::Vnc, s(""), s("Sala 301")),
                (s("Servidor"), s("192.0.2.220"), Some(2222), Protocol::Ssh, s("suporte"), s("Sala 301")),
            ]
        );
        assert_eq!(entries[0].tags, vec![s("estacao"), s("recepcao")]);
    }

    #[test]
    fn csv_quoted_field_keeps_its_line_break_in_the_row() {
        let text = "Nome;Host;Obs\r\n\"PDV 1\";192.0.2.10;\"linha 1\r\nlinha 2; fim\";\r\n\r\n\"PDV 2\";192.0.2.11;ok\r\n";
        let table = parse_csv(text);
        assert_eq!(table.head, [s("Nome"), s("Host"), s("Obs")]);
        assert_eq!(
            table.rows,
            vec![
                vec![s("PDV 1"), s("192.0.2.10"), s("linha 1\nlinha 2; fim"), s("")],
                vec![s("PDV 2"), s("192.0.2.11"), s("ok")],
            ]
        );
    }

    #[test]
    fn csv_stray_quote_inside_a_field_stays_in_its_row() {
        let table = parse_csv("Nome;Host\nTV 32\";192.0.2.1\nPDV 2;192.0.2.2\n");
        assert_eq!(table.rows, vec![vec![s("TV 32\""), s("192.0.2.1")], vec![s("PDV 2"), s("192.0.2.2")]]);
    }

    #[test]
    fn csv_with_comma_and_no_header_match_keeps_host_only_rows() {
        let table = parse_csv("a,b\nx,192.0.2.9\n");
        assert_eq!(table.separator, ',');
        let entries = csv_entries(&table, &[Field::Name, Field::Host]);
        assert_eq!(entries.len(), 1);
        assert_eq!((entries[0].name.as_str(), entries[0].protocol.clone()), ("x", Protocol::Ssh));
        assert!(csv_entries(&table, &[Field::Name, Field::Ignore]).is_empty());
    }

    #[test]
    fn csv_saved_by_excel_in_windows_1252_keeps_its_accents() {
        let dir = std::env::temp_dir().join(format!("trinect-cp1252-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("maquinas.csv");
        // "Estação 301" and "Sala – Recepção" as Excel writes them.
        std::fs::write(
            &path,
            b"Nome;Host;Grupo\r\nEsta\xe7\xe3o 301;192.0.2.10;Sala \x96 Recep\xe7\xe3o\r\n",
        )
        .unwrap();
        let entries = read(Source::Csv, &path).unwrap();
        assert_eq!((entries[0].name.as_str(), entries[0].group.as_str()), ("Estação 301", "Sala – Recepção"));
        // UTF-8 stays as it is.
        std::fs::write(&path, "Nome;Host\nEstação 302;192.0.2.11\n").unwrap();
        assert_eq!(read(Source::Csv, &path).unwrap()[0].name, "Estação 302");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn existing() -> Catalog {
        let mut connection = Connection::new();
        connection.id = s("old");
        connection.name = s("Estação 403 antigo");
        connection.host = s("192.0.2.143");
        connection.services = Services { sftp: true, vnc: false, ssh: true };
        Catalog { folders: vec![s("Sala 204")], connections: vec![connection], ..Catalog::default() }
    }

    #[test]
    fn plan_merges_ssh_and_vnc_and_finds_duplicates_by_host_and_port() {
        let entries = read(Source::MRemoteNg, &fixture("confCons.xml")).unwrap();
        let (rows, ignored) = plan(&entries, &existing());
        assert_eq!(rows.len(), 2);
        assert!(rows[0].merged);
        assert_eq!(rows[0].services, Services { sftp: true, vnc: true, ssh: true });
        assert_eq!(rows[0].duplicate.as_deref(), Some("old"));
        assert_eq!(rows[1].duplicate, None);
        assert_eq!(
            ignored,
            vec![Ignored { name: s("Switch"), protocol: Protocol::Unsupported(s("TELNET")) }]
        );
    }

    #[test]
    fn same_host_on_another_port_is_not_a_duplicate() {
        let catalog = existing();
        let ssh = Services { sftp: true, vnc: false, ssh: true };
        assert_eq!(duplicate_of(&catalog, "192.0.2.143", ssh, 2222, 5900), None);
        assert_eq!(duplicate_of(&catalog, "192.0.2.143", ssh, 22, 5900).as_deref(), Some("old"));
        let vnc = Services { sftp: false, vnc: true, ssh: false };
        assert_eq!(duplicate_of(&catalog, "192.0.2.143", vnc, 22, 5900), None);
    }

    #[test]
    fn apply_adds_updates_copies_and_reuses_groups() {
        let mut catalog = existing();
        let entries = read(Source::MRemoteNg, &fixture("confCons.xml")).unwrap();
        let (rows, _) = plan(&entries, &catalog);
        let copy_name = |name: &str| format!("{name} (cópia)");
        let labels = Labels { copy_name: &copy_name, notes: "notas" };
        let outcome =
            apply(&mut catalog, &rows, &[(true, OnDuplicate::Copy), (true, OnDuplicate::Skip)], "", &labels);
        assert_eq!((outcome.added, outcome.updated, outcome.skipped), (2, 0, 0));
        assert_eq!(catalog.connections[1].name, "Estação 403 (cópia)");
        // "Salas/Sala 204" reuses the existing "Sala 204".
        assert_eq!(catalog.connections[1].folder, "Sala 204");
        assert!(catalog.connections[1].vnc.tunnel);
        assert_eq!(catalog.connections[2].folder, "Servidores");
        assert!(catalog.connections[2].inherit, "imported into a group, it follows the group credentials");

        let mut catalog = existing();
        let outcome = apply(
            &mut catalog,
            &rows,
            &[(true, OnDuplicate::Update), (false, OnDuplicate::Skip)],
            "Novas",
            &labels,
        );
        assert_eq!((outcome.added, outcome.updated, outcome.skipped), (0, 1, 1));
        assert_eq!(catalog.connections.len(), 1);
        assert!(catalog.connections[0].services.vnc);
        assert_eq!(catalog.connections[0].name, "Estação 403 antigo");
    }

    #[test]
    fn a_read_only_team_is_never_where_an_import_lands() {
        let mut catalog = existing();
        catalog.teams.push(team::Source {
            id: s("eq"),
            name: s("Equipe"),
            kind: team::Kind::Folder,
            source: s("equipe.toml"),
            mode: team::Mode::Ro,
            synced: None,
            unloaded: false,
        });
        catalog.folders = vec![s("@eq/Sala 204")];
        catalog.connections[0].folder = s("@eq/Sala 204");
        catalog.normalize();
        let entries = read(Source::MRemoteNg, &fixture("confCons.xml")).unwrap();
        let (rows, _) = plan(&entries, &catalog);
        assert_eq!(rows[0].duplicate.as_deref(), Some("old"));
        assert!(!updatable(&catalog, &rows[0]), "only copy or skip");
        let copy_name = |name: &str| format!("{name} (cópia)");
        let labels = Labels { copy_name: &copy_name, notes: "notas" };
        let outcome = apply(
            &mut catalog,
            &rows,
            &[(true, OnDuplicate::Update), (true, OnDuplicate::Skip)],
            "",
            &labels,
        );
        assert_eq!((outcome.added, outcome.updated, outcome.skipped), (1, 0, 1));
        assert_eq!(catalog.get("old").unwrap().name, "Estação 403 antigo", "the team copy is untouched");
        outcome.groups.iter().for_each(|group| assert!(!group.starts_with('@'), "{group}"));
        let outcome = apply(&mut catalog, &rows[..1], &[(true, OnDuplicate::Copy)], "", &labels);
        assert_eq!(outcome.groups, ["Salas/Sala 204"], "the team group of the same name is not reused");
    }

    #[test]
    fn ip_range_stays_in_one_network() {
        let range = ip_range("192.0.2.201", "192.0.2.203").unwrap();
        assert_eq!(
            range.iter().map(|ip| ip.to_string()).collect::<Vec<_>>(),
            ["192.0.2.201", "192.0.2.202", "192.0.2.203"]
        );
        assert_eq!(ip_range("192.0.2.1", "192.0.3.2"), Err(RangeError::Network));
        assert_eq!(ip_range("192.0.2.9", "192.0.2.1"), Err(RangeError::Order));
        assert_eq!(ip_range("192.0.2.0", "192.0.2.255"), Err(RangeError::TooMany));
        assert_eq!(ip_range("x", "192.0.2.1"), Err(RangeError::Network));
        assert_eq!(bulk_name("Estação {n}", "501", 2), "Estação 503");
        assert_eq!(bulk_name("servidor-{n}", "01", 0), "servidor-01");
        assert_eq!(bulk_name("servidor-{n}", "01", 11), "servidor-12");
        assert_eq!(bulk_name("servidor-{n}", "x", 1), "servidor-2");
    }
}
