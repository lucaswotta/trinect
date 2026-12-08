//! The tree of the SFTP column without drawing: which rows it has, in what
//! order, and which of them are selected.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use trinect_ssh::sftp::{self, Entry, EntryKind};

use crate::i18n::t;

pub enum Listing {
    Loading,
    Loaded(Vec<Entry>),
    Failed(String),
}

/// The columns of the tree besides the name, `FS_COLS` of the mockup.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sort {
    #[default]
    Name,
    Size,
    Modified,
    Permissions,
    Owner,
}

pub const COLUMNS: [Sort; 4] = [Sort::Size, Sort::Modified, Sort::Permissions, Sort::Owner];

impl Sort {
    pub fn width(self) -> f32 {
        match self {
            Sort::Name => 0.0,
            Sort::Size => 64.0,
            Sort::Modified => 116.0,
            Sort::Permissions => 84.0,
            Sort::Owner => 72.0,
        }
    }

    pub fn title(self) -> String {
        match self {
            Sort::Name => t!("sftp-column-name"),
            Sort::Size => t!("sftp-column-size"),
            Sort::Modified => t!("sftp-column-modified"),
            Sort::Permissions => t!("sftp-column-permissions"),
            Sort::Owner => t!("sftp-column-owner"),
        }
    }

    /// The text of `entry` in this column.
    pub fn text(self, entry: &Entry, owners: &Owners) -> String {
        match self {
            Sort::Name => entry.name.clone(),
            Sort::Size if entry.kind == EntryKind::Dir => String::new(),
            Sort::Size => super::human_size(entry.size),
            Sort::Modified => super::date(entry.modified),
            Sort::Permissions => entry.mode.map(super::mode_string).unwrap_or_default(),
            Sort::Owner => owners.label(entry).unwrap_or_default(),
        }
    }
}

/// The user and group names of the server, from its `/etc/passwd` and
/// `/etc/group`: SFTP version 3 only carries the numbers. Users of a
/// directory service are not in those files and keep their numbers.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Owners {
    users: HashMap<u32, String>,
    groups: HashMap<u32, String>,
}

impl Owners {
    /// Both files have the name first and the number third, split by `:`.
    /// When two names share a number (`root` and `toor` on uid 0), the
    /// first line wins, as it does for `getpwuid` on the server.
    pub fn parse(passwd: &str, group: &str) -> Self {
        let names = |file: &str| {
            let mut names = HashMap::new();
            for line in file.lines() {
                let mut fields = line.split(':');
                let Some(name) = fields.next().filter(|name| !name.is_empty() && !name.starts_with('#'))
                else {
                    continue;
                };
                if let Some(id) = fields.nth(1).and_then(|id| id.parse().ok()) {
                    names.entry(id).or_insert_with(|| name.to_string());
                }
            }
            names
        };
        Self { users: names(passwd), groups: names(group) }
    }

    pub fn user(&self, uid: u32) -> String {
        self.users.get(&uid).cloned().unwrap_or_else(|| uid.to_string())
    }

    pub fn group(&self, gid: u32) -> String {
        self.groups.get(&gid).cloned().unwrap_or_else(|| gid.to_string())
    }

    /// `root:root`, or the numbers the server has no name for.
    pub fn label(&self, entry: &Entry) -> Option<String> {
        Some(format!("{}:{}", self.user(entry.uid?), self.group(entry.gid?)))
    }

    /// The number of a user typed as a name or a number.
    pub fn uid(&self, typed: &str) -> Option<u32> {
        id_of(&self.users, typed)
    }

    pub fn gid(&self, typed: &str) -> Option<u32> {
        id_of(&self.groups, typed)
    }
}

fn id_of(names: &HashMap<u32, String>, typed: &str) -> Option<u32> {
    let typed = typed.trim();
    typed.parse().ok().or_else(|| names.iter().find(|(_, name)| *name == typed).map(|(id, _)| *id))
}

/// Names as a person orders them: without case, and a run of digits by its
/// value, so `log-2` comes before `log-10`.
pub fn natural(a: &str, b: &str) -> Ordering {
    let (mut left, mut right) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (left.peek().copied(), right.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let number = |chars: &mut std::iter::Peekable<std::str::Chars<'_>>| {
                    let mut digits = String::new();
                    while let Some(digit) = chars.next_if(char::is_ascii_digit) {
                        digits.push(digit);
                    }
                    digits
                };
                let (x, y) = (number(&mut left), number(&mut right));
                let (x, y) = (x.trim_start_matches('0'), y.trim_start_matches('0'));
                let order = x.len().cmp(&y.len()).then_with(|| x.cmp(y));
                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some(x), Some(y)) => {
                let order = x.to_lowercase().cmp(y.to_lowercase());
                if order != Ordering::Equal {
                    return order;
                }
                left.next();
                right.next();
            }
        }
    }
}

/// Folders first, then by `key`, backwards when not `ascending`; equal
/// keys fall back to the name.
pub fn sorted(entries: &[Entry], key: Sort, ascending: bool) -> Vec<&Entry> {
    let mut entries: Vec<&Entry> = entries.iter().collect();
    entries.sort_by(|a, b| {
        let folders = (b.kind == EntryKind::Dir).cmp(&(a.kind == EntryKind::Dir));
        let by_name = || natural(&a.name, &b.name);
        let order = match key {
            Sort::Name => by_name(),
            Sort::Size => a.size.cmp(&b.size).then_with(by_name),
            Sort::Modified => a.modified.cmp(&b.modified).then_with(by_name),
            Sort::Permissions => a.mode.cmp(&b.mode).then_with(by_name),
            Sort::Owner => (a.uid, a.gid).cmp(&(b.uid, b.gid)).then_with(by_name),
        };
        folders.then(if ascending { order } else { order.reverse() })
    });
    entries
}

/// `dir` and each folder between it and `path`, the last one included.
pub fn chain(root: &str, path: &str) -> Vec<String> {
    let mut folders = Vec::new();
    let mut current = path.to_string();
    while current != root && current.len() > root.len() && current.starts_with(root) {
        folders.push(current.clone());
        current = sftp::parent(&current);
    }
    folders.reverse();
    folders
}

/// What a folder shows in place of its items.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Note {
    Loading,
    Empty,
    Failed(String),
}

/// One line of the tree, top to bottom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    Entry { entry: Entry, depth: usize, expanded: bool },
    Note { depth: usize, note: Note },
}

impl Row {
    pub fn entry(&self) -> Option<&Entry> {
        match self {
            Row::Entry { entry, .. } => Some(entry),
            Row::Note { .. } => None,
        }
    }

    pub fn path(&self) -> Option<&str> {
        self.entry().map(|entry| entry.path.as_str())
    }
}

/// What decides the rows besides the listings.
pub struct View<'a> {
    pub expanded: &'a HashSet<String>,
    pub sort: (Sort, bool),
    pub show_hidden: bool,
    /// The open folder and the filter of its items' names.
    pub filter: Option<(&'a str, &'a str)>,
}

/// The rows of `dir` and of each open folder under it.
pub fn flatten(dir: &str, dirs: &HashMap<String, Listing>, view: &View<'_>) -> Vec<Row> {
    let mut rows = Vec::new();
    push_rows(&mut rows, dir, 0, dirs, view);
    rows
}

fn push_rows(rows: &mut Vec<Row>, dir: &str, depth: usize, dirs: &HashMap<String, Listing>, view: &View<'_>) {
    let entries = match dirs.get(dir) {
        Some(Listing::Loaded(entries)) => entries,
        Some(Listing::Failed(error)) => {
            return rows.push(Row::Note { depth, note: Note::Failed(error.clone()) });
        }
        Some(Listing::Loading) | None => return rows.push(Row::Note { depth, note: Note::Loading }),
    };
    let before = rows.len();
    for entry in sorted(entries, view.sort.0, view.sort.1) {
        if !view.show_hidden && entry.is_hidden() {
            continue;
        }
        if let Some((open, pattern)) = view.filter
            && open == dir
            && !name_matches(&entry.name, pattern)
        {
            continue;
        }
        let expanded = entry.kind == EntryKind::Dir && view.expanded.contains(&entry.path);
        rows.push(Row::Entry { entry: entry.clone(), depth, expanded });
        if expanded {
            push_rows(rows, &entry.path, depth + 1, dirs, view);
        }
    }
    if rows.len() == before {
        rows.push(Row::Note { depth, note: Note::Empty });
    }
}

/// Whether `name` passes the filter `pattern`, ignoring case: a part of
/// the name, or the whole name when the pattern has `*` or `?`.
pub fn name_matches(name: &str, pattern: &str) -> bool {
    let (name, pattern) = (name.to_lowercase(), pattern.trim().to_lowercase());
    if !pattern.contains(['*', '?']) {
        return name.contains(&pattern);
    }
    let (name, pattern): (Vec<char>, Vec<char>) = (name.chars().collect(), pattern.chars().collect());
    // The last `*` seen and the name position it was tried at: on a
    // mismatch it takes one more character.
    let (mut at, mut next) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while at < name.len() {
        match pattern.get(next) {
            Some('*') => {
                star = Some((next, at));
                next += 1;
            }
            Some(&c) if c == '?' || c == name[at] => {
                at += 1;
                next += 1;
            }
            _ => match star {
                Some((star_at, tried)) => {
                    next = star_at + 1;
                    at = tried + 1;
                    star = Some((star_at, tried + 1));
                }
                None => return false,
            },
        }
    }
    pattern[next..].iter().all(|&c| c == '*')
}

/// The index of the row of `path`.
pub fn position(rows: &[Row], path: &str) -> Option<usize> {
    rows.iter().position(|row| row.path() == Some(path))
}

/// The nearest row with an item from `from`, walking `step` rows at a time
/// and stopping at the ends.
pub fn step(rows: &[Row], from: Option<usize>, step: isize) -> Option<usize> {
    let last = rows.len().checked_sub(1)?;
    let direction = if step < 0 { -1 } else { 1 };
    let mut index = match from {
        Some(from) => from.saturating_add_signed(step).min(last),
        None if step < 0 => last,
        None => 0,
    };
    // A note is not an item: go on in the same direction, then back.
    for direction in [direction, -direction] {
        let mut probe = index as isize;
        while (0..=last as isize).contains(&probe) {
            if rows[probe as usize].entry().is_some() {
                return Some(probe as usize);
            }
            probe += direction;
        }
        index = index.min(last);
    }
    None
}

/// The row of the folder `index` is in.
pub fn parent_row(rows: &[Row], index: usize) -> Option<usize> {
    let depth = match rows.get(index)? {
        Row::Entry { depth, .. } | Row::Note { depth, .. } => *depth,
    };
    rows[..index].iter().rposition(|row| matches!(row, Row::Entry { depth: above, .. } if *above < depth))
}

/// The next row after `from` whose name starts with `typed`, wrapping
/// around; `from` itself counts when `inclusive`.
pub fn find_prefix(rows: &[Row], from: Option<usize>, typed: &str, inclusive: bool) -> Option<usize> {
    let typed = typed.to_lowercase();
    let start = match from {
        Some(from) if inclusive => from,
        Some(from) => from + 1,
        None => 0,
    };
    (0..rows.len())
        .map(|offset| (start + offset) % rows.len())
        .find(|&index| rows[index].entry().is_some_and(|entry| entry.name.to_lowercase().starts_with(&typed)))
}

/// The selected items: `cursor` is the one the keyboard moves and single
/// actions use, `anchor` where a Shift range starts.
#[derive(Default)]
pub struct Selection {
    paths: HashSet<String>,
    anchor: Option<String>,
    cursor: Option<String>,
}

impl Selection {
    pub fn contains(&self, path: &str) -> bool {
        self.paths.contains(path)
    }

    pub fn len(&self) -> usize {
        self.paths.len()
    }

    pub fn cursor(&self) -> Option<&str> {
        self.cursor.as_deref()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Only `path`.
    pub fn only(&mut self, path: &str) {
        self.paths.clear();
        self.paths.insert(path.to_string());
        self.anchor = Some(path.to_string());
        self.cursor = Some(path.to_string());
    }

    /// The keyboard cursor on `path` with nothing selected, so a key that
    /// acts on the selection does not reach a folder the user only went to.
    pub fn focus(&mut self, path: &str) {
        self.paths.clear();
        self.anchor = Some(path.to_string());
        self.cursor = Some(path.to_string());
    }

    /// Drops the selected items for which `keep` is false.
    pub fn retain(&mut self, mut keep: impl FnMut(&str) -> bool) {
        self.paths.retain(|path| keep(path));
    }

    /// Ctrl+click: `path` joins or leaves the others.
    pub fn toggle(&mut self, path: &str) {
        if !self.paths.remove(path) {
            self.paths.insert(path.to_string());
        }
        self.anchor = Some(path.to_string());
        self.cursor = Some(path.to_string());
    }

    /// Shift+click or Shift+arrow: everything from the anchor to `path`.
    pub fn extend(&mut self, rows: &[Row], path: &str) {
        let anchor = self.anchor.clone().unwrap_or_else(|| path.to_string());
        let (Some(from), Some(to)) = (position(rows, &anchor), position(rows, path)) else {
            return self.only(path);
        };
        self.paths = rows[from.min(to)..=from.max(to)]
            .iter()
            .filter_map(|row| row.path().map(str::to_string))
            .collect();
        self.anchor = Some(anchor);
        self.cursor = Some(path.to_string());
    }

    pub fn all(&mut self, rows: &[Row]) {
        self.paths = rows.iter().filter_map(|row| row.path().map(str::to_string)).collect();
    }

    /// A renamed item stays selected under its new path.
    pub fn renamed(&mut self, from: &str, to: &str) {
        if self.paths.remove(from) {
            self.paths.insert(to.to_string());
        }
        for slot in [&mut self.anchor, &mut self.cursor] {
            if slot.as_deref() == Some(from) {
                *slot = Some(to.to_string());
            }
        }
    }

    /// The selected items the tree shows, top to bottom, without the ones
    /// inside a selected folder: acting on the folder already covers them.
    pub fn entries(&self, rows: &[Row]) -> Vec<Entry> {
        let mut entries: Vec<Entry> = Vec::new();
        for entry in rows.iter().filter_map(Row::entry).filter(|entry| self.paths.contains(&entry.path)) {
            let covered = entries.iter().any(|above| {
                above.kind == EntryKind::Dir
                    && !above.symlink
                    && entry.path.strip_prefix(&above.path).is_some_and(|rest| rest.starts_with('/'))
            });
            if !covered {
                entries.push(entry.clone());
            }
        }
        entries
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, kind: EntryKind, size: u64) -> Entry {
        Entry {
            name: sftp::file_name(path).into(),
            path: path.into(),
            kind,
            symlink: false,
            size,
            modified: None,
            mode: None,
            uid: None,
            gid: None,
        }
    }

    fn sample() -> Vec<Row> {
        filtered(None)
    }

    fn filtered(filter: Option<(&str, &str)>) -> Vec<Row> {
        let mut dirs = HashMap::new();
        dirs.insert(
            "/".to_string(),
            Listing::Loaded(vec![
                entry("/b.log", EntryKind::File, 1),
                entry("/logs", EntryKind::Dir, 0),
                entry("/.oculto", EntryKind::File, 1),
                entry("/vazia", EntryKind::Dir, 0),
                entry("/a.txt", EntryKind::File, 9),
            ]),
        );
        dirs.insert(
            "/logs".to_string(),
            Listing::Loaded(vec![
                entry("/logs/app-10.log", EntryKind::File, 1),
                entry("/logs/app-2.log", EntryKind::File, 1),
            ]),
        );
        dirs.insert("/vazia".to_string(), Listing::Loaded(Vec::new()));
        let expanded = HashSet::from(["/logs".to_string(), "/vazia".to_string()]);
        flatten(
            "/",
            &dirs,
            &View { expanded: &expanded, sort: (Sort::Name, true), show_hidden: false, filter },
        )
    }

    fn paths(rows: &[Row]) -> Vec<&str> {
        rows.iter().map(|row| row.path().unwrap_or("-")).collect()
    }

    #[test]
    fn the_tree_opens_each_folder_down_to_the_path() {
        assert_eq!(chain("/", "/home/ops"), vec!["/home".to_string(), "/home/ops".to_string()]);
        assert_eq!(
            chain("/home", "/home/ops/logs"),
            vec!["/home/ops".to_string(), "/home/ops/logs".to_string()]
        );
        assert!(chain("/home/ops", "/etc").is_empty());
        assert!(chain("/", "/").is_empty());
    }

    #[test]
    fn folders_come_first_in_any_order() {
        let entries = [
            entry("/b.log", EntryKind::File, 1),
            entry("/logs", EntryKind::Dir, 0),
            entry("/A.txt", EntryKind::File, 9),
        ];
        let names = |key, ascending| {
            sorted(&entries, key, ascending).iter().map(|e| e.name.clone()).collect::<Vec<_>>()
        };
        assert_eq!(names(Sort::Name, true), ["logs", "A.txt", "b.log"]);
        assert_eq!(names(Sort::Size, false), ["logs", "A.txt", "b.log"]);
        assert_eq!(names(Sort::Size, true), ["logs", "b.log", "A.txt"]);
    }

    #[test]
    fn names_sort_by_the_value_of_their_numbers() {
        let mut names = vec!["log-10", "log-2", "Log-1", "log", "log-02", "a100", "a99b"];
        names.sort_by(|a, b| natural(a, b));
        assert_eq!(names, ["a99b", "a100", "log", "Log-1", "log-02", "log-2", "log-10"]);
    }

    #[test]
    fn the_rows_follow_the_open_folders() {
        let rows = sample();
        assert_eq!(
            paths(&rows),
            ["/logs", "/logs/app-2.log", "/logs/app-10.log", "/vazia", "-", "/a.txt", "/b.log"]
        );
        assert_eq!(rows[4], Row::Note { depth: 1, note: Note::Empty });
        assert_eq!(parent_row(&rows, 2), Some(0));
        assert_eq!(parent_row(&rows, 4), Some(3));
        assert_eq!(parent_row(&rows, 5), None);
    }

    #[test]
    fn the_filter_keeps_matching_names_of_the_open_folder() {
        assert_eq!(paths(&filtered(Some(("/", "B.L")))), ["/b.log"]);
        assert_eq!(paths(&filtered(Some(("/", "*.log")))), ["/b.log"]);
        // Inside another folder the filter does not apply.
        assert_eq!(
            paths(&filtered(Some(("/logs", "app-1*")))),
            ["/logs", "/logs/app-10.log", "/vazia", "-", "/a.txt", "/b.log"]
        );
        assert_eq!(paths(&filtered(Some(("/", "nada")))), ["-"]);
    }

    #[test]
    fn owners_show_by_name_and_are_typed_by_name() {
        let owners = Owners::parse(
            "root:x:0:0:root:/root:/bin/bash\n# comentário\nops:x:1000:1000::/home/ops:/bin/bash\nruim\n",
            "root:x:0:\nadm:x:4:ops\n",
        );
        let mut file = entry("/a", EntryKind::File, 1);
        (file.uid, file.gid) = (Some(0), Some(4));
        assert_eq!(owners.label(&file).as_deref(), Some("root:adm"));
        (file.uid, file.gid) = (Some(1000), Some(1000));
        // A group the file does not name keeps its number.
        assert_eq!(Sort::Owner.text(&file, &owners), "ops:1000");
        assert_eq!(
            (owners.uid("ops"), owners.uid(" 33 "), owners.uid("ninguem")),
            (Some(1000), Some(33), None)
        );
        assert_eq!(owners.gid("adm"), Some(4));
        // Without the files, the numbers.
        assert_eq!(Sort::Owner.text(&file, &Owners::default()), "1000:1000");
    }

    #[test]
    fn owners_keep_the_first_name_of_a_shared_number() {
        let owners = Owners::parse(
            "root:x:0:0::/root:/bin/sh\ntoor:x:0:0::/root:/bin/csh\n",
            "wheel:x:0:root\nroot:x:0:\n",
        );
        assert_eq!((owners.user(0), owners.group(0)), ("root".to_string(), "wheel".to_string()));
    }

    #[test]
    fn wildcards_cover_the_whole_name() {
        assert!(name_matches("syslog.2.gz", "*.gz"));
        assert!(name_matches("syslog.2.gz", "sys*.?.gz"));
        assert!(name_matches("a.gz", "*"));
        assert!(!name_matches("syslog.gz.bak", "*.gz"));
        assert!(!name_matches("syslog.2.gz", "sys?.gz"));
        assert!(name_matches("App.LOG", "app"));
        assert!(name_matches("abcbc", "*bc"));
    }

    #[test]
    fn the_arrows_skip_notes_and_stop_at_the_ends() {
        let rows = sample();
        assert_eq!(step(&rows, None, 1), Some(0));
        assert_eq!(step(&rows, None, -1), Some(6));
        assert_eq!(step(&rows, Some(3), 1), Some(5));
        assert_eq!(step(&rows, Some(5), -1), Some(3));
        assert_eq!(step(&rows, Some(6), 1), Some(6));
        assert_eq!(step(&rows, Some(1), -20), Some(0));
        assert_eq!(step(&[], None, 1), None);
    }

    #[test]
    fn typing_jumps_to_the_next_name_with_the_prefix() {
        let rows = sample();
        assert_eq!(find_prefix(&rows, None, "A", false), Some(1));
        assert_eq!(find_prefix(&rows, Some(1), "a", false), Some(2));
        assert_eq!(find_prefix(&rows, Some(1), "app-2", true), Some(1));
        assert_eq!(find_prefix(&rows, Some(5), "a", false), Some(1));
        assert_eq!(find_prefix(&rows, Some(0), "z", false), None);
    }

    #[test]
    fn shift_selects_the_range_and_ctrl_toggles() {
        let rows = sample();
        let mut selection = Selection::default();
        selection.only("/logs/app-2.log");
        selection.extend(&rows, "/a.txt");
        assert_eq!(selection.len(), 4);
        assert!(selection.contains("/vazia") && !selection.contains("/b.log"));
        selection.extend(&rows, "/logs");
        assert_eq!(selection.len(), 2);
        selection.toggle("/b.log");
        selection.toggle("/logs/app-2.log");
        let names: Vec<String> = selection.entries(&rows).into_iter().map(|entry| entry.path).collect();
        assert_eq!(names, ["/logs", "/b.log"]);
    }

    #[test]
    fn a_selected_folder_covers_what_is_selected_inside_it() {
        let rows = sample();
        let mut selection = Selection::default();
        selection.all(&rows);
        let names: Vec<String> = selection.entries(&rows).into_iter().map(|entry| entry.path).collect();
        assert_eq!(names, ["/logs", "/vazia", "/a.txt", "/b.log"]);
    }

    #[test]
    fn going_to_a_folder_leaves_nothing_to_delete() {
        let rows = sample();
        let mut selection = Selection::default();
        selection.all(&rows);
        selection.focus("/logs");
        assert_eq!(selection.cursor(), Some("/logs"));
        assert!(selection.entries(&rows).is_empty());
        selection.extend(&rows, "/vazia");
        assert_eq!(selection.len(), 4);
        selection.retain(|path| path != "/logs/app-2.log");
        assert_eq!(selection.len(), 3);
    }
}
