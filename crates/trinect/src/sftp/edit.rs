//! Remote files opened in the local editor: a copy in a temporary folder,
//! sent back whenever the editor saves it.

use std::collections::hash_map::RandomState;
use std::ffi::OsString;
use std::hash::{BuildHasher, Hasher};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::SystemTime;

use trinect_ssh::Stamp;

use crate::i18n::t;

#[derive(Debug, Clone, PartialEq)]
pub enum EditState {
    Watching,
    Sending,
    /// The remote file changed since it was opened or last sent.
    Conflict,
    Failed(String),
}

pub struct Edit {
    pub remote: String,
    pub local: PathBuf,
    /// The remote file as last read or written.
    pub remote_stamp: Stamp,
    /// The local copy's modification time when last read or sent.
    pub local_modified: Option<SystemTime>,
    pub state: EditState,
}

impl Edit {
    pub fn new(remote: String, local: PathBuf, remote_stamp: Stamp) -> Self {
        let local_modified = modified(&local);
        Self { remote, local, remote_stamp, local_modified, state: EditState::Watching }
    }

    /// The local modification time when the editor saved since the last
    /// check.
    pub fn saved(&self) -> Option<SystemTime> {
        if self.state != EditState::Watching {
            return None;
        }
        modified(&self.local).filter(|time| Some(*time) != self.local_modified)
    }

    /// The copy holds what the server may not have: saved since it was
    /// last sent, or not sent for a conflict or a failure.
    pub fn unsent(&self) -> bool {
        self.state != EditState::Watching || modified(&self.local) != self.local_modified
    }
}

/// Copies what was not sent of `edits` into `dir`, beside files of the same
/// name, before the session's copies are deleted; returns where they went.
pub fn keep_unsent(edits: &[Edit], dir: &Path) -> Vec<PathBuf> {
    let mut kept = Vec::new();
    for edit in edits.iter().filter(|edit| edit.unsent()) {
        let Some(name) = edit.local.file_name().and_then(|name| name.to_str()) else { continue };
        let target = super::unique_local(dir, name, &kept);
        // A copy and not a rename: the runtime folder is often another
        // file system.
        match std::fs::create_dir_all(dir).and_then(|()| std::fs::copy(&edit.local, &target)) {
            Ok(_) => kept.push(target),
            Err(error) => log::error!("{} -> {}: {error}", edit.local.display(), target.display()),
        }
    }
    kept
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|metadata| metadata.modified()).ok()
}

const EDIT_PREFIX: &str = "trinect-edit-";

/// Where a session keeps its copies: under `$XDG_RUNTIME_DIR`, which only
/// the user can open, or else the temporary folder, with a name another
/// local user cannot guess and create first. Nothing is created yet.
pub fn session_dir() -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .unwrap_or_else(std::env::temp_dir);
    remove_stale(&base);
    let random = RandomState::new().build_hasher().finish();
    base.join(format!("{EDIT_PREFIX}{}-{random:016x}", std::process::id()))
}

/// Removes the edit folders of Trinect processes that are gone, which a
/// forced exit leaves behind with their copies. Where the system does not
/// tell whether a process runs, the folders stay.
fn remove_stale(base: &Path) {
    let Ok(entries) = std::fs::read_dir(base) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let pid = name
            .to_str()
            .and_then(|name| name.strip_prefix(EDIT_PREFIX)?.split('-').next()?.parse::<u32>().ok());
        if let Some(pid) = pid
            && pid != std::process::id()
            && process_runs(pid) == Some(false)
        {
            // Best effort: a folder of another user in a shared /tmp is not
            // ours to remove, and the sticky bit refuses it.
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Whether the process `pid` runs, as `/proc` tells on Linux.
#[cfg(target_os = "linux")]
fn process_runs(pid: u32) -> Option<bool> {
    Some(Path::new("/proc").join(pid.to_string()).exists())
}

/// Whether the process `pid` runs. One that is gone but still held open
/// by another program has an exit code; one of another user that refuses
/// to open runs.
#[cfg(windows)]
fn process_runs(pid: u32) -> Option<bool> {
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, GetLastError, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    // SAFETY: the handle is checked before use and closed once read.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return Some(GetLastError() == ERROR_ACCESS_DENIED);
        }
        let mut code = 0u32;
        let read = GetExitCodeProcess(handle, &mut code);
        CloseHandle(handle);
        Some(read == 0 || code == STILL_ACTIVE as u32)
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
fn process_runs(_pid: u32) -> Option<bool> {
    None
}

/// Creates `path` for the user alone, failing when it exists: a folder
/// another local user made there first could be read, or its copy swapped
/// and then sent to the server.
fn private_dir(path: &Path) -> std::io::Result<()> {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

/// Writes `contents` into a new folder for one file under the session's
/// edit folder, so two remote files with the same name do not meet.
pub fn local_copy(edit_dir: &Path, name: &str, contents: &[u8]) -> std::io::Result<PathBuf> {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let name =
        super::safe_local_name(name).ok_or_else(|| std::io::Error::other(t!("sftp-invalid-file-name")))?;
    match private_dir(edit_dir) {
        // Made by an earlier copy of this session: the name is not guessed.
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists && edit_dir.is_dir() => {}
        result => result?,
    }
    let dir = edit_dir.join(COUNTER.fetch_add(1, Ordering::Relaxed).to_string());
    private_dir(&dir)?;
    let path = dir.join(name);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&path)?.write_all(contents)?;
    Ok(path)
}

/// Extensions whose default action is to run the file, even without an
/// executable bit: on Windows and macOS, and on a Linux desktop where Wine
/// takes `.exe`, `.msi` and `.lnk`, a JRE takes `.jar` and the desktop
/// runs launchers.
const RUNS_WHEN_OPENED: &str = "\
    app appimage appinstaller application appref-ms appx bat chm cmd com command cpl desktop \
    diagcab exe gadget hta inf ins isp jar js jse library-ms lnk msc msi msix msp mst pif ps1 psd1 \
    psm1 py pyw reg run scf scpt scr sct search-ms settingcontent-ms sh shb shs terminal tool url \
    vb vbe vbs website workflow ws wsc wsf wsh xbap";

fn runs_when_opened(path: &Path) -> bool {
    path.extension().and_then(|extension| extension.to_str()).is_some_and(|extension| {
        RUNS_WHEN_OPENED.split_whitespace().any(|listed| listed.eq_ignore_ascii_case(extension))
    })
}

/// Opens a file or folder with the program the desktop associates with it.
pub fn open_with_system(path: &Path) -> Result<(), String> {
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    spawn(std::process::Command::new(program), path)
}

/// Opens a local copy to be edited. A file the desktop would run, such as a
/// `.bat` or `.exe` from the server, goes to the text editor instead.
pub fn open_for_editing(path: &Path) -> Result<(), String> {
    if !runs_when_opened(path) {
        return open_with_system(path);
    }
    let failed =
        |error: String| t!("sftp-open-local-failed", path = path.display().to_string(), error = error);
    let command = if cfg!(windows) {
        std::process::Command::new("notepad.exe")
    } else if cfg!(target_os = "macos") {
        let mut command = std::process::Command::new("open");
        command.arg("-t");
        command
    } else {
        // `xdg-open` would pick the program by the file's own type.
        let args = linux_text_editor(path).map_err(failed)?;
        let mut command = std::process::Command::new(&args[0]);
        command.args(&args[1..]);
        return command.spawn().map(drop).map_err(|error| failed(error.to_string()));
    };
    spawn(command, path)
}

fn spawn(mut command: std::process::Command, path: &Path) -> Result<(), String> {
    command.arg(path);
    command.spawn().map(drop).map_err(|error| {
        t!("sftp-open-local-failed", path = path.display().to_string(), error = error.to_string())
    })
}

/// The command line of the desktop's default program for `text/plain`,
/// opening `path`.
fn linux_text_editor(path: &Path) -> Result<Vec<OsString>, String> {
    let output = std::process::Command::new("xdg-mime")
        .args(["query", "default", "text/plain"])
        .output()
        .map_err(|error| format!("xdg-mime: {error}"))?;
    let id = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if id.is_empty() {
        return Err(t!("sftp-no-text-editor"));
    }
    let home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")));
    let system = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    home.into_iter()
        .chain(system.split(':').map(PathBuf::from))
        .find_map(|dir| std::fs::read_to_string(dir.join("applications").join(&id)).ok())
        .and_then(|entry| exec_line(&entry).and_then(|exec| exec_args(exec, path)))
        .ok_or_else(|| t!("sftp-no-text-editor"))
}

/// The `Exec` key of the `[Desktop Entry]` group; the groups of actions
/// below it have their own.
fn exec_line(entry: &str) -> Option<&str> {
    let mut in_main = false;
    for line in entry.lines().map(str::trim) {
        if line.starts_with('[') {
            in_main = line == "[Desktop Entry]";
        } else if in_main && let Some(exec) = line.strip_prefix("Exec=") {
            return Some(exec);
        }
    }
    None
}

/// Splits an `Exec` value as the Desktop Entry specification quotes it and
/// puts `path` in place of the file and URL field codes, or at the end when
/// there is none. Other field codes are dropped.
fn exec_args(exec: &str, path: &Path) -> Option<Vec<OsString>> {
    let mut words: Vec<String> = Vec::new();
    let mut word: Option<String> = None;
    let mut chars = exec.chars();
    let mut quoted = false;
    while let Some(char) = chars.next() {
        match char {
            '"' => {
                quoted = !quoted;
                word.get_or_insert_default();
            }
            '\\' if quoted => word.get_or_insert_default().push(chars.next()?),
            ' ' | '\t' if !quoted => words.extend(word.take()),
            _ => word.get_or_insert_default().push(char),
        }
    }
    if quoted {
        return None;
    }
    words.extend(word);
    // A field code as the program would run the file itself.
    if words.first().is_none_or(|program| program.starts_with('%')) {
        return None;
    }
    let mut args = Vec::new();
    let mut placed = false;
    for word in words {
        match word.as_str() {
            "%f" | "%F" | "%u" | "%U" => {
                args.push(path.as_os_str().to_owned());
                placed = true;
            }
            code if code.len() == 2 && code.starts_with('%') && code != "%%" => {}
            _ => args.push(word.replace("%%", "%").into()),
        }
    }
    if !placed {
        args.push(path.as_os_str().to_owned());
    }
    Some(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_save_is_seen_once_until_the_copy_is_sent() {
        let dir = std::env::temp_dir().join(format!("trinect-edit-test-{}", std::process::id()));
        let path = local_copy(&dir, "nota.txt", b"a").unwrap();
        let mut edit = Edit::new("/tmp/nota.txt".into(), path.clone(), Stamp { size: 1, modified: Some(1) });
        assert_eq!(edit.saved(), None);

        let later = SystemTime::now() + std::time::Duration::from_secs(5);
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(later).unwrap();
        assert_eq!(edit.saved(), Some(later));
        edit.state = EditState::Sending;
        assert_eq!(edit.saved(), None);
        edit.local_modified = Some(later);
        edit.state = EditState::Watching;
        assert_eq!(edit.saved(), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn what_was_not_sent_is_kept_when_the_session_closes() {
        let base = std::env::temp_dir().join(format!("trinect-edit-keep-{}", std::process::id()));
        let (edits_dir, kept_dir) = (base.join("edits"), base.join("Downloads"));
        let stamp = Stamp { size: 1, modified: Some(1) };
        std::fs::create_dir_all(&base).unwrap();
        let copy = |name: &str| {
            let path = local_copy(&edits_dir, name, b"a").unwrap();
            Edit::new(format!("/etc/{name}"), path, stamp)
        };
        let sent = copy("hosts");
        let saved = copy("nginx.conf");
        let later = SystemTime::now() + std::time::Duration::from_secs(5);
        std::fs::write(&saved.local, "novo").unwrap();
        std::fs::File::options().write(true).open(&saved.local).unwrap().set_modified(later).unwrap();
        let mut refused = copy("app.conf");
        refused.state = EditState::Conflict;
        // A file of the same name already in the folder stays as it is.
        std::fs::create_dir_all(&kept_dir).unwrap();
        std::fs::write(kept_dir.join("nginx.conf"), "outro").unwrap();

        assert!(!sent.unsent() && saved.unsent() && refused.unsent());
        let kept = keep_unsent(&[sent, saved, refused], &kept_dir);
        assert_eq!(kept, [kept_dir.join("nginx (2).conf"), kept_dir.join("app.conf")]);
        assert_eq!(std::fs::read(&kept[0]).unwrap(), b"novo");
        assert_eq!(std::fs::read(kept_dir.join("nginx.conf")).unwrap(), b"outro");
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn scripts_and_programs_are_not_run() {
        for name in [
            "teste.bat",
            "TESTE.CMD",
            "a.vbs",
            "a.hta",
            "setup.exe",
            "atalho.lnk",
            "x.ps1",
            "app.jar",
            "a.msi",
            "x.desktop",
        ] {
            assert!(runs_when_opened(Path::new(name)), "{name}");
        }
        for name in ["nginx.conf", "app.log", "README", "notas.txt", ".bashrc"] {
            assert!(!runs_when_opened(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn the_copy_stays_in_its_folder() {
        let dir = std::env::temp_dir().join(format!("trinect-edit-escape-{}", std::process::id()));
        let path = local_copy(&dir, "../../.bashrc", b"").unwrap();
        assert_eq!(path.parent().and_then(Path::parent), Some(dir.as_path()));
        assert_eq!(path.file_name().unwrap(), ".._.._.bashrc");
        assert!(local_copy(&dir, "..", b"").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn session_folders_are_not_guessed() {
        let (first, second) = (session_dir(), session_dir());
        assert_ne!(first, second);
        let name = first.file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with(&format!("{EDIT_PREFIX}{}-", std::process::id())), "{name}");
    }

    #[cfg(unix)]
    #[test]
    fn copies_are_for_the_user_alone() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("trinect-edit-private-{}", std::process::id()));
        let path = local_copy(&dir, "senha.conf", b"TOKEN=1").unwrap();
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&dir), mode(path.parent().unwrap()), mode(&path)), (0o700, 0o700, 0o600));
        assert_eq!(std::fs::read(&path).unwrap(), b"TOKEN=1");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_folder_made_by_someone_else_is_refused() {
        let dir = std::env::temp_dir().join(format!("trinect-edit-taken-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(private_dir(&dir).unwrap_err().kind(), std::io::ErrorKind::AlreadyExists);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(any(target_os = "linux", windows))]
    #[test]
    fn folders_of_ended_processes_are_removed() {
        let base = std::env::temp_dir().join(format!("trinect-edit-stale-{}", std::process::id()));
        // Above Linux's limit, and a multiple of 4 as Windows ids are: no
        // process has it.
        let ended = base.join(format!("{EDIT_PREFIX}4294967292-0"));
        let running = base.join(format!("{EDIT_PREFIX}{}-0", std::process::id()));
        for dir in [&ended, &running] {
            std::fs::create_dir_all(dir.join("0")).unwrap();
        }
        assert_eq!(process_runs(std::process::id()), Some(true));
        remove_stale(&base);
        assert!(!ended.exists());
        assert!(running.exists());
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn the_text_editor_of_a_desktop_entry_gets_the_file() {
        let entry = "[Desktop Entry]\nName=Text Editor\nExec=gnome-text-editor %U\n\n\
                     [Desktop Action new-window]\nExec=gnome-text-editor --new-window\n";
        let exec = exec_line(entry).unwrap();
        assert_eq!(exec, "gnome-text-editor %U");
        let path = Path::new("/tmp/1/setup.exe");
        assert_eq!(exec_args(exec, path).unwrap(), ["gnome-text-editor", "/tmp/1/setup.exe"]);

        let quoted = r#""/opt/My Editor/bin/edit" --icon %i -x "a \"b\"" 100%% %f"#;
        assert_eq!(
            exec_args(quoted, path).unwrap(),
            ["/opt/My Editor/bin/edit", "--icon", "-x", "a \"b\"", "100%", "/tmp/1/setup.exe"]
        );
        // Without a field code the file goes at the end.
        assert_eq!(exec_args("kwrite", path).unwrap(), ["kwrite", "/tmp/1/setup.exe"]);
        assert_eq!(exec_args("\"open", path), None);
        assert_eq!(exec_args("%F", path), None);
    }
}
