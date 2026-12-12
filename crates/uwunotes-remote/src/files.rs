//! Listing, reading and saving one file over an open SFTP session.
//!
//! Saving never empties the file first: the new contents go to a temporary
//! file in a folder only the session's user can open, next to the file, take
//! over the old one's mode, and then replace it by two renames — old file into
//! that folder, new one into place (docs/remote-files.md §6.4). A save that
//! stops half-way leaves the old file as it was or puts it back; only if
//! that fails too are both left in the folder, named in the error.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uwunotes_fs::{Eol, FileStamp, LoadedFile, MAX_FILE_BYTES};
use uwussh_core::sftp::join;
use uwussh_core::{EntryKind, FileSession, SftpError};

use crate::error::{RemoteError, RemoteResult};

/// What a server file looked like when it was last read or written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteStamp {
    /// SFTP knows seconds; this is those times 1000.
    pub mtime_ms: u64,
    pub size: u64,
    pub sha256: String,
}

/// A file or folder in a listing.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteEntry {
    pub name: String,
    pub path: String,
    pub kind: EntryKind,
    pub size: u64,
    pub modified_ms: Option<u64>,
    pub link: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteListing {
    /// Canonical: `~`, `..` and links resolved by the server.
    pub path: String,
    /// Folders first, then by name, as uwussh-core sorts them.
    pub entries: Vec<RemoteEntry>,
}

/// A file read from a server: the same as a local one, plus its stamp.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteLoaded {
    #[serde(flatten)]
    pub file: LoadedFile,
    pub remote: RemoteStamp,
}

/// The fields of a save, next to the text (`x-uwu-meta`, like a local save).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteWriteMeta {
    pub host_id: uuid::Uuid,
    pub path: String,
    pub sudo: bool,
    pub encoding: String,
    pub bom: bool,
    pub eol: Eol,
    /// What the tab last read or wrote; `None` overwrites without checking.
    pub expected: Option<RemoteStamp>,
    pub allow_unmappable: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSaved {
    pub stamp: RemoteStamp,
}

/// The home folder for `""` and `~`, anything else as the server resolves it.
pub async fn list(files: &FileSession, path: &str) -> RemoteResult<RemoteListing> {
    let wanted = match path.trim() {
        "" | "~" => ".",
        other => other,
    };
    let path = files.client.canonicalize(wanted).await?;
    let entries = files
        .client
        .list(&path)
        .await?
        .into_iter()
        .map(|entry| RemoteEntry {
            name: entry.name,
            path: entry.path,
            kind: entry.kind,
            size: entry.size,
            modified_ms: entry.modified_ms,
            link: entry.link,
        })
        .collect();
    Ok(RemoteListing { path, entries })
}

/// Read and decode a file. A link is followed once, here: the tab keeps the
/// real path, so a save replaces the file and not the link.
pub async fn read(
    files: &FileSession,
    path: &str,
    forced: Option<&str>,
) -> RemoteResult<RemoteLoaded> {
    let path = files.client.canonicalize(path).await?;
    let attrs = files.client.not_a_link(&path).await?;
    if attrs.file_type().is_dir() {
        return Err(RemoteError::from(uwunotes_fs::FsError::IsDirectory {
            path: path.clone().into(),
        }));
    }
    // A server that leaves the mode out says nothing either way.
    if attrs.permissions.is_some() && !attrs.file_type().is_file() {
        return Err(RemoteError::new("notAFile", "That path is not an ordinary file.").at(&path));
    }
    if attrs.len() > MAX_FILE_BYTES {
        return Err(too_large(&path, attrs.len()));
    }
    let bytes = download(files, &path).await?;
    let stamp = stamp_of(attrs.mtime, bytes.len() as u64, &bytes);
    let file = uwunotes_fs::decode_bytes(
        path,
        &bytes,
        FileStamp {
            mtime_ms: stamp.mtime_ms as i64,
            size: stamp.size,
            read_only: false,
        },
        forced,
    )?;
    Ok(RemoteLoaded {
        file,
        remote: stamp,
    })
}

/// Encode and save `text` to `meta.path`. See the module comment.
pub async fn write(
    files: &FileSession,
    meta: &RemoteWriteMeta,
    text: &str,
) -> RemoteResult<RemoteSaved> {
    let path = meta.path.as_str();
    let existing = match files.client.not_a_link(path).await {
        Ok(attrs) if attrs.file_type().is_dir() => {
            return Err(uwunotes_fs::FsError::IsDirectory { path: path.into() }.into())
        }
        Ok(attrs) => Some(attrs),
        Err(SftpError::NotFound { .. }) => None,
        // The tab holds the real path: a link there now was put there since.
        Err(SftpError::Link { .. }) => return Err(changed(path)),
        Err(error) => return Err(error.into()),
    };

    // A file that disappeared is no conflict, as for a local file: there is no
    // rival edit to protect.
    if let (Some(expected), Some(attrs)) = (&meta.expected, &existing) {
        let same_stat = attrs.mtime.map(|t| u64::from(t) * 1000) == Some(expected.mtime_ms)
            && attrs.size == Some(expected.size);
        // Only touched, or saved back unchanged: the contents decide.
        if !same_stat && sha256(&download(files, path).await?) != expected.sha256 {
            return Err(changed(path));
        }
    }

    let bytes = uwunotes_fs::encode_text(
        Path::new(path),
        text,
        &meta.encoding,
        meta.bom,
        meta.eol,
        meta.allow_unmappable,
    )?;

    let (dir, name) = split(path)?;
    let local = tempfile::tempdir()
        .map_err(|error| RemoteError::other(format!("no temporary folder: {error}")))?;
    let source = local.path().join("new");
    std::fs::write(&source, &bytes)
        .map_err(|error| RemoteError::other(format!("could not stage the file: {error}")))?;

    // A folder of our own, closed to others before anything is written into
    // it: the new contents and the old file wait there, never readable by
    // others, and as root its owner is root, so chmod_as_root accepts it
    // whoever owns the folder around it.
    let private = join(
        dir,
        &format!(
            ".{name}.uwunotes-{}",
            &uuid::Uuid::new_v4().simple().to_string()[..8]
        ),
    );
    files.client.mkdir(&private).await?;
    let backup = join(&private, "old");
    let replaced = async {
        files.chmod(&private, 0o700).await?;
        let never = AtomicBool::new(false);
        let temp = files
            .client
            .upload(&source, &private, false, &never, &|_| {})
            .await?;
        if let Some(mode) = existing.as_ref().and_then(|attrs| attrs.permissions) {
            files.chmod(&temp, mode & 0o7777).await?;
        }
        if existing.is_some() {
            files.client.rename(path, &backup).await?;
        }
        files.client.rename(&temp, path).await
    }
    .await;
    if let Err(error) = replaced {
        // Put the old file back if it was moved. When that fails, or the
        // connection cannot even tell, nothing is deleted and the error says
        // where the old file may be.
        let stranded = existing.is_some()
            && match files.client.not_a_link(&backup).await {
                Err(SftpError::NotFound { .. }) => false,
                Ok(_) => files.client.rename(&backup, path).await.is_err(),
                Err(_) => true,
            };
        if stranded {
            return Err(RemoteError::other(format!(
                "{error}. The old file may be in {backup}, the new contents next to it."
            ))
            .at(path));
        }
        let _ = files.remove(&private).await;
        return Err(error.into());
    }
    // shortcut: a failed cleanup leaves the closed folder with the old file
    // behind silently; report it once saves have a way to warn.
    let _ = files.remove(&private).await;

    let attrs = files.client.not_a_link(path).await?;
    Ok(RemoteSaved {
        stamp: stamp_of(attrs.mtime, bytes.len() as u64, &bytes),
    })
}

fn changed(path: &str) -> RemoteError {
    uwunotes_fs::FsError::Changed { path: path.into() }.into()
}

fn stamp_of(mtime: Option<u32>, size: u64, bytes: &[u8]) -> RemoteStamp {
    RemoteStamp {
        mtime_ms: mtime.map_or(0, |t| u64::from(t) * 1000),
        size,
        sha256: sha256(bytes),
    }
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// `/etc/nginx/nginx.conf` → (`/etc/nginx`, `nginx.conf`).
fn split(path: &str) -> RemoteResult<(&str, &str)> {
    match path.rsplit_once('/') {
        Some((dir, name)) if !name.is_empty() => Ok((if dir.is_empty() { "/" } else { dir }, name)),
        _ => Err(RemoteError::other("not a file path").at(path)),
    }
}

/// The whole file, at most [`MAX_FILE_BYTES`]: the download is cancelled as
/// soon as it passes that, even if the file grew after it was looked at.
async fn download(files: &FileSession, path: &str) -> RemoteResult<Vec<u8>> {
    let local = tempfile::tempdir()
        .map_err(|error| RemoteError::other(format!("no temporary folder: {error}")))?;
    let cancel = AtomicBool::new(false);
    let total = AtomicU64::new(0);
    let progress = |n: u64| {
        if total.fetch_add(n, Ordering::Relaxed) + n > MAX_FILE_BYTES {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let target = match files
        .client
        .download(path, local.path(), false, &cancel, &progress)
        .await
    {
        Ok(target) => target,
        Err(SftpError::Cancelled) => return Err(too_large(path, total.load(Ordering::Relaxed))),
        Err(error) => return Err(error.into()),
    };
    let bytes = std::fs::read(&target)
        .map_err(|error| RemoteError::other(format!("could not read the download: {error}")))?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(too_large(path, bytes.len() as u64));
    }
    Ok(bytes)
}

fn too_large(path: &str, size: u64) -> RemoteError {
    uwunotes_fs::FsError::TooLarge {
        path: path.into(),
        size,
        limit: MAX_FILE_BYTES,
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::split;

    #[test]
    fn a_path_splits_into_folder_and_name() {
        assert_eq!(split("/etc/hosts").unwrap(), ("/etc", "hosts"));
        assert_eq!(split("/motd").unwrap(), ("/", "motd"));
        assert!(split("/etc/").is_err());
        assert!(split("hosts").is_err());
    }
}
