//! Remote files opened in the local editor: a copy in a temporary folder,
//! sent back whenever the editor saves it.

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
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|metadata| metadata.modified()).ok()
}

/// A new folder for one file under the session's edit folder, so two
/// remote files with the same name do not meet.
pub fn local_copy(edit_dir: &Path, name: &str) -> std::io::Result<PathBuf> {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let name =
        super::safe_local_name(name).ok_or_else(|| std::io::Error::other(t!("sftp-invalid-file-name")))?;
    let dir = edit_dir.join(COUNTER.fetch_add(1, Ordering::Relaxed).to_string());
    std::fs::create_dir_all(&dir)?;
    Ok(dir.join(name))
}

/// Opens a file or folder with the program the desktop associates with it.
pub fn open_with_system(path: &Path) -> Result<(), String> {
    let mut command = if cfg!(windows) {
        std::process::Command::new("explorer")
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("open")
    } else {
        std::process::Command::new("xdg-open")
    };
    command.arg(path);
    command.spawn().map(drop).map_err(|error| {
        t!("sftp-open-local-failed", path = path.display().to_string(), error = error.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_save_is_seen_once_until_the_copy_is_sent() {
        let dir = std::env::temp_dir().join(format!("trinect-edit-test-{}", std::process::id()));
        let path = local_copy(&dir, "nota.txt").unwrap();
        std::fs::write(&path, "a").unwrap();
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
    fn the_copy_stays_in_its_folder() {
        let dir = std::env::temp_dir().join(format!("trinect-edit-escape-{}", std::process::id()));
        let path = local_copy(&dir, "../../.bashrc").unwrap();
        assert_eq!(path.parent().and_then(Path::parent), Some(dir.as_path()));
        assert_eq!(path.file_name().unwrap(), ".._.._.bashrc");
        assert!(local_copy(&dir, "..").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
