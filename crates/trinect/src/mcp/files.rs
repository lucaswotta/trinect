//! The file tools, on an SFTP channel of their own over the session's SSH
//! login, apart from the SFTP column the user works in.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use trinect_ssh::{EntryKind, Link};

use super::tools;
use crate::i18n::t;

/// `listar_arquivos` names at most this many entries.
const MAX_ENTRIES: usize = 1000;
pub const DEFAULT_READ: u64 = 64 * 1024;
pub const MAX_READ: u64 = 1024 * 1024;

/// What the AI asked to change in the files of a session; each waits for
/// Permitir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Upload { from: PathBuf, to: String },
    Delete { path: String },
    Rename { from: String, to: String },
}

impl Change {
    /// The change as the question shows it.
    pub fn shown(&self) -> String {
        match self {
            Change::Upload { from, to } => format!("{} \u{2192} {to}", from.display()),
            Change::Delete { path } => path.clone(),
            Change::Rename { from, to } => format!("{from} \u{2192} {to}"),
        }
    }

    pub async fn apply(self, link: Arc<Link>) -> Value {
        let done = match &self {
            Change::Upload { from, to } => upload(&link, from, to).await,
            Change::Delete { path } => async { link.connection().await?.sftp().await?.remove(path).await }
                .await
                .map(|()| t!("mcp-file-deleted", path = path.as_str()))
                .map_err(|error| error.to_string()),
            Change::Rename { from, to } => {
                async { link.connection().await?.sftp().await?.rename(from, to).await }
                    .await
                    .map(|()| t!("mcp-file-renamed", from = from.as_str(), to = to.as_str()))
                    .map_err(|error| error.to_string())
            }
        };
        match done {
            Ok(text) => tools::text(text),
            Err(error) => tools::error(error),
        }
    }
}

/// `listar_arquivos`: the folder's entries, folders first.
pub async fn list(link: Arc<Link>, path: String) -> Value {
    let listed = async {
        let sftp = link.connection().await?.sftp().await?;
        let folder = sftp.canonicalize(&path).await?;
        let entries = sftp.list(&folder).await?;
        Ok::<_, trinect_ssh::Error>((folder, entries))
    }
    .await;
    let (folder, entries) = match listed {
        Ok(listed) => listed,
        Err(error) => return tools::error(error.to_string()),
    };
    let total = entries.len();
    let entries: Vec<Value> = entries
        .iter()
        .take(MAX_ENTRIES)
        .map(|entry| {
            json!({
                "nome": entry.name,
                "tipo": match entry.kind {
                    EntryKind::Dir => "folder",
                    EntryKind::File => "file",
                    EntryKind::Other => "other",
                },
                "link": entry.symlink,
                "tamanho": entry.size,
                "modificado": entry.modified,
                "modo": entry.mode.map(|mode| format!("{mode:o}")),
            })
        })
        .collect();
    let mut result = json!({ "pasta": folder, "itens": entries });
    if total > MAX_ENTRIES {
        result["aviso"] = json!(t!("mcp-files-cut", shown = MAX_ENTRIES, total = total));
    }
    tools::data(&result)
}

/// `ler_arquivo`: the end of a text file, up to `limit` bytes; a `.gz` is
/// unpacked on the server, as "Ver" does.
pub async fn read(link: Arc<Link>, path: String, limit: u64) -> Value {
    let read = async {
        let connection = link.connection().await?;
        if path.to_ascii_lowercase().ends_with(".gz") {
            let quoted = crate::sftp::shell_quote(&path);
            let command = format!("gzip -dc -- {quoted} | tail -c {limit}"); // shell
            let ran = connection.exec(&command, None).await?;
            let cut = ran.output.len() as u64 >= limit;
            return Ok((ran.output, cut));
        }
        let sftp = connection.sftp().await?;
        let size = sftp.stamp(&path).await?.map_or(0, |stamp| stamp.size);
        let start = size.saturating_sub(limit);
        let mut bytes = Vec::new();
        sftp.open_read(&path, start)
            .await?
            .take(size - start)
            .read_to_end(&mut bytes)
            .await
            .map_err(trinect_ssh::Error::from)?;
        Ok::<_, trinect_ssh::Error>((bytes, start > 0))
    }
    .await;
    let (bytes, cut) = match read {
        Ok(read) => read,
        Err(error) => return tools::error(error.to_string()),
    };
    if bytes.contains(&0) {
        return tools::error(t!("mcp-file-binary"));
    }
    let mut result = json!({ "caminho": path, "texto": String::from_utf8_lossy(&bytes) });
    if cut {
        result["aviso"] = json!(t!("mcp-file-cut", bytes = limit));
    }
    tools::data(&result)
}

/// `baixar_arquivo`: copies the file to `into`, a folder or a file that
/// does not exist yet; an existing file is never written over.
pub async fn download(link: Arc<Link>, path: String, into: PathBuf) -> Value {
    // The name comes from the server: made safe so `..` or `\` cannot
    // leave the folder.
    let name = crate::sftp::safe_local_name(trinect_ssh::sftp::file_name(&path));
    let name = match name {
        Some(name) => name,
        None if into.is_dir() => return tools::error(t!("mcp-file-no-name", path = path.as_str())),
        None => String::new(),
    };
    let target = match free_target(&into, &name) {
        Ok(target) => target,
        Err(text) => return tools::error(text),
    };
    let copied = async {
        let sftp = link.connection().await?.sftp().await?;
        let mut remote = sftp.open_read(&path, 0).await?;
        let mut local = tokio::fs::OpenOptions::new().write(true).create_new(true).open(&target).await?;
        let bytes = tokio::io::copy(&mut remote, &mut local).await?;
        local.flush().await?;
        Ok::<_, trinect_ssh::Error>(bytes)
    }
    .await;
    match copied {
        Ok(bytes) => tools::data(&json!({ "arquivo_local": target.display().to_string(), "bytes": bytes })),
        Err(error) => {
            let _ = tokio::fs::remove_file(&target).await;
            tools::error(error.to_string())
        }
    }
}

async fn upload(link: &Link, from: &Path, to: &str) -> Result<String, String> {
    let mut local =
        tokio::fs::File::open(from).await.map_err(|error| format!("{}: {error}", from.display()))?;
    let sent = async {
        let sftp = link.connection().await?.sftp().await?;
        // A folder takes the file inside it, under its own name.
        let to = match sftp.stat(to).await? {
            Some(entry) if entry.kind == EntryKind::Dir => {
                let name =
                    from.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
                trinect_ssh::sftp::join(to, &name)
            }
            _ => to.to_owned(),
        };
        let mut remote = sftp.open_write(&to, 0).await?;
        let bytes = tokio::io::copy(&mut local, &mut remote).await?;
        remote.shutdown().await?;
        Ok::<_, trinect_ssh::Error>((to, bytes))
    }
    .await;
    sent.map(|(to, bytes)| t!("mcp-file-uploaded", path = to.as_str(), bytes = bytes))
        .map_err(|error| error.to_string())
}

/// Where a download goes: `into` itself when it is a new file, else the
/// file's name in the folder `into`, numbered when taken.
fn free_target(into: &Path, name: &str) -> Result<PathBuf, String> {
    if !into.is_dir() {
        if into.exists() {
            return Err(t!("mcp-file-exists", path = into.display().to_string()));
        }
        return Ok(into.to_path_buf());
    }
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, Some(extension)),
        _ => (name, None),
    };
    (0..1000)
        .map(|number| {
            let numbered = if number == 0 { stem.to_owned() } else { format!("{stem} ({number})") };
            into.join(match extension {
                Some(extension) => format!("{numbered}.{extension}"),
                None => numbered,
            })
        })
        .find(|candidate| !candidate.exists())
        .ok_or_else(|| t!("mcp-file-exists", path = into.join(name).display().to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_download_never_writes_over_a_file() {
        let dir = std::env::temp_dir().join(format!("trinect-mcp-files-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(free_target(&dir, "vendas.log").unwrap(), dir.join("vendas.log"));
        std::fs::write(dir.join("vendas.log"), b"x").unwrap();
        assert_eq!(free_target(&dir, "vendas.log").unwrap(), dir.join("vendas (1).log"));
        assert_eq!(free_target(&dir, "LEIAME").unwrap(), dir.join("LEIAME"));
        assert!(free_target(&dir.join("vendas.log"), "outro").is_err(), "an existing file is refused");
        assert_eq!(free_target(&dir.join("novo.txt"), "outro").unwrap(), dir.join("novo.txt"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_change_shows_its_paths() {
        let rename = Change::Rename { from: "/a".into(), to: "/b".into() };
        assert_eq!(rename.shown(), "/a \u{2192} /b");
    }
}
