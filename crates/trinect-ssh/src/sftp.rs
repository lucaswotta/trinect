//! SFTP on a subsystem channel of a [`Connection`].

use std::io::SeekFrom;

use russh::ChannelMsg;
use russh_sftp::client::SftpSession;
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::client::fs::{File, Metadata};
use russh_sftp::protocol::{FileAttributes, FileType, OpenFlags, StatusCode};
use tokio::io::{AsyncSeekExt, AsyncWriteExt};

use crate::{Connection, Error};

/// What a directory entry is; a symlink is resolved to what it points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    Dir,
    File,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub path: String,
    pub kind: EntryKind,
    pub symlink: bool,
    pub size: u64,
    /// Seconds since the Unix epoch.
    pub modified: Option<u32>,
    /// Permission bits, without the file type.
    pub mode: Option<u32>,
    pub uid: Option<u32>,
    pub gid: Option<u32>,
}

impl Entry {
    fn new(name: String, path: String, metadata: &Metadata, symlink: bool) -> Self {
        let kind = match metadata.file_type() {
            FileType::Dir => EntryKind::Dir,
            FileType::File => EntryKind::File,
            _ => EntryKind::Other,
        };
        Self {
            name,
            path,
            kind,
            symlink,
            size: metadata.size.unwrap_or(0),
            modified: metadata.mtime,
            mode: metadata.permissions.map(|mode| mode & 0o7777),
            uid: metadata.uid,
            gid: metadata.gid,
        }
    }

    pub fn is_hidden(&self) -> bool {
        self.name.starts_with('.')
    }
}

/// Size and modification time, to tell whether a file changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    pub size: u64,
    pub modified: Option<u32>,
}

/// Added to the name of the file [`Sftp::write_file`] writes before it takes
/// the place of the original.
const TEMP_SUFFIX: &str = ".trinect-tmp";

/// `path` joined to `name` with `/`, as SFTP paths are on the wire.
pub fn join(path: &str, name: &str) -> String {
    if path.ends_with('/') { format!("{path}{name}") } else { format!("{path}/{name}") }
}

/// The parent of a remote path; `/` is its own parent.
pub fn parent(path: &str) -> String {
    match path.trim_end_matches('/').rsplit_once('/') {
        Some(("", _)) | None => "/".to_string(),
        Some((parent, _)) => parent.to_string(),
    }
}

/// The last component of a remote path.
pub fn file_name(path: &str) -> &str {
    path.trim_end_matches('/').rsplit('/').next().unwrap_or(path)
}

impl Connection {
    /// Opens a session channel running the server's `sftp` subsystem.
    pub async fn sftp(&self) -> Result<Sftp, Error> {
        let mut channel = self.handle.channel_open_session().await?;
        channel.request_subsystem(true, "sftp").await?;
        loop {
            match channel.wait().await {
                Some(ChannelMsg::Success) => break,
                Some(ChannelMsg::Failure | ChannelMsg::Close) | None => {
                    // A protocol name, like "exec" and "shell": the app
                    // puts it inside a sentence in the interface language.
                    return Err(Error::Refused("SFTP".to_string()));
                }
                Some(_) => {}
            }
        }
        let session = SftpSession::new(channel.into_stream()).await?;
        Ok(Sftp { session })
    }
}

/// An SFTP session. Requests from clones of an `Arc<Sftp>` share the channel.
pub struct Sftp {
    session: SftpSession,
}

impl Sftp {
    /// The absolute form of `path`; `.` is the login directory.
    pub async fn canonicalize(&self, path: &str) -> Result<String, Error> {
        Ok(self.session.canonicalize(path).await?)
    }

    /// The entries of a directory, folders first, then by name.
    pub async fn list(&self, path: &str) -> Result<Vec<Entry>, Error> {
        let mut entries = Vec::new();
        for item in self.session.read_dir(path).await? {
            let name = item.file_name();
            let item_path = join(path, &name);
            let metadata = item.metadata();
            let entry = if metadata.is_symlink() {
                // A broken link is listed as what it is.
                match self.session.metadata(item_path.as_str()).await {
                    Ok(target) => Entry::new(name, item_path, &target, true),
                    Err(_) => Entry::new(name, item_path, &metadata, true),
                }
            } else {
                Entry::new(name, item_path, &metadata, false)
            };
            entries.push(entry);
        }
        entries.sort_by(|a, b| {
            (a.kind != EntryKind::Dir, a.name.to_lowercase())
                .cmp(&(b.kind != EntryKind::Dir, b.name.to_lowercase()))
        });
        Ok(entries)
    }

    /// `None` when the path does not exist.
    pub async fn stat(&self, path: &str) -> Result<Option<Entry>, Error> {
        match self.session.metadata(path).await {
            Ok(metadata) => {
                Ok(Some(Entry::new(file_name(path).to_string(), path.to_string(), &metadata, false)))
            }
            Err(SftpError::Status(status)) if status.status_code == StatusCode::NoSuchFile => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    pub async fn stamp(&self, path: &str) -> Result<Option<Stamp>, Error> {
        Ok(self.stat(path).await?.map(|entry| Stamp { size: entry.size, modified: entry.modified }))
    }

    pub async fn mkdir(&self, path: &str) -> Result<(), Error> {
        Ok(self.session.create_dir(path).await?)
    }

    /// Creates `path` and the folders above it that are missing.
    pub async fn mkdir_all(&self, path: &str) -> Result<(), Error> {
        let mut missing = Vec::new();
        let mut current = path.trim_end_matches('/').to_string();
        while !current.is_empty() && current != "/" && self.stat(&current).await?.is_none() {
            missing.push(current.clone());
            current = parent(&current);
        }
        for dir in missing.into_iter().rev() {
            self.mkdir(&dir).await?;
        }
        Ok(())
    }

    pub async fn rename(&self, from: &str, to: &str) -> Result<(), Error> {
        Ok(self.session.rename(from, to).await?)
    }

    /// Renames over an existing `to`: atomically where the server has the
    /// `posix-rename` extension, by removing `to` first otherwise.
    pub async fn replace(&self, from: &str, to: &str) -> Result<(), Error> {
        if self.session.posix_rename(from, to).await? {
            return Ok(());
        }
        if self.stat(to).await?.is_some() {
            self.session.remove_file(to).await?;
        }
        self.rename(from, to).await
    }

    /// Removes a file, or a folder with everything in it. Symlinks are
    /// removed, never followed.
    pub async fn remove(&self, path: &str) -> Result<(), Error> {
        let metadata = self.session.symlink_metadata(path).await?;
        if !metadata.is_dir() {
            return Ok(self.session.remove_file(path).await?);
        }
        let mut folders = vec![path.to_string()];
        let mut order = Vec::new();
        while let Some(folder) = folders.pop() {
            for item in self.session.read_dir(folder.as_str()).await? {
                let item_path = join(&folder, &item.file_name());
                if item.metadata().is_dir() {
                    folders.push(item_path);
                } else {
                    self.session.remove_file(item_path).await?;
                }
            }
            order.push(folder);
        }
        for folder in order.into_iter().rev() {
            self.session.remove_dir(folder).await?;
        }
        Ok(())
    }

    /// Sets the permission bits (`0o7777` at most).
    pub async fn chmod(&self, path: &str, mode: u32) -> Result<(), Error> {
        let attributes = FileAttributes { permissions: Some(mode & 0o7777), ..FileAttributes::empty() };
        Ok(self.session.set_metadata(path, attributes).await?)
    }

    /// SFTP version 3 carries numeric ids only; names are resolved by the
    /// server's shell, not here.
    pub async fn chown(&self, path: &str, uid: u32, gid: u32) -> Result<(), Error> {
        let attributes = FileAttributes { uid: Some(uid), gid: Some(gid), ..FileAttributes::empty() };
        Ok(self.session.set_metadata(path, attributes).await?)
    }

    /// Opens `path` for reading from byte `offset`.
    pub async fn open_read(&self, path: &str, offset: u64) -> Result<File, Error> {
        let mut file = self.session.open(path).await?;
        file.seek(SeekFrom::Start(offset)).await?;
        Ok(file)
    }

    /// Opens `path` for writing from byte `offset`, creating it when missing
    /// and keeping what comes before `offset`.
    pub async fn open_write(&self, path: &str, offset: u64) -> Result<File, Error> {
        let flags = if offset == 0 {
            OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::TRUNCATE
        } else {
            OpenFlags::WRITE | OpenFlags::CREATE
        };
        let mut file = self.session.open_with_flags(path, flags).await?;
        file.seek(SeekFrom::Start(offset)).await?;
        Ok(file)
    }

    pub async fn read_file(&self, path: &str) -> Result<Vec<u8>, Error> {
        Ok(self.session.read(path).await?)
    }

    /// Replaces the contents of `path`, keeping its permissions and owner.
    /// The contents go to a temporary file beside it that takes its place
    /// once complete, so a dropped link leaves the old file whole. Where
    /// the server refuses that, as in a folder the user cannot write to or
    /// for a file of another owner that a rename would give to the user,
    /// the file is rewritten in place and `false` is returned.
    pub async fn write_file(&self, path: &str, contents: &[u8]) -> Result<bool, Error> {
        // A link keeps pointing at the file it pointed at, now with the new
        // contents, instead of being replaced by a file.
        let target = match self.session.symlink_metadata(path).await {
            Ok(metadata) if metadata.is_symlink() => self.canonicalize(path).await?,
            _ => path.to_string(),
        };
        let temp = format!("{target}{TEMP_SUFFIX}");
        let original = self.stat(&target).await?;
        match self.write_beside(&temp, contents, original.as_ref()).await {
            Ok(()) => {
                self.replace(&temp, &target).await?;
                Ok(true)
            }
            Err(error) if !error.is_retryable() => {
                let _ = self.session.remove_file(temp.as_str()).await;
                self.session.write(target.as_str(), contents).await?;
                Ok(false)
            }
            Err(error) => {
                // Fails as well when the link is gone; the file left then
                // can be read by the user only.
                let _ = self.session.remove_file(temp.as_str()).await;
                Err(error)
            }
        }
    }

    /// Writes `contents` to `temp` with the owner and permissions of
    /// `original`.
    async fn write_beside(&self, temp: &str, contents: &[u8], original: Option<&Entry>) -> Result<(), Error> {
        // Until the original's mode is applied, the contents of a file
        // others cannot read are readable by the user only. A temporary
        // file left by an interrupted save would keep its own mode, so it
        // is removed and created anew.
        let _ = self.session.remove_file(temp).await;
        let flags = OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE;
        let attributes = FileAttributes { permissions: original.map(|_| 0o600), ..FileAttributes::empty() };
        let mut file = self.session.open_with_flags_and_attributes(temp, flags, attributes).await?;
        file.write_all(contents).await?;
        // Waits for the server to confirm every write.
        file.shutdown().await?;
        let Some(original) = original else { return Ok(()) };
        // Before the mode: a change of owner may clear the setuid bits.
        if let (Some(uid), Some(gid)) = (original.uid, original.gid) {
            self.chown(temp, uid, gid).await?;
        }
        if let Some(mode) = original.mode {
            self.chmod(temp, mode).await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_and_splits_remote_paths() {
        assert_eq!(join("/", "etc"), "/etc");
        assert_eq!(join("/home/ops", "a b"), "/home/ops/a b");
        assert_eq!(parent("/home/ops/"), "/home");
        assert_eq!(parent("/home"), "/");
        assert_eq!(parent("/"), "/");
        assert_eq!(file_name("/home/ops/notas.txt"), "notas.txt");
        assert_eq!(file_name("/home/ops/"), "ops");
    }
}
