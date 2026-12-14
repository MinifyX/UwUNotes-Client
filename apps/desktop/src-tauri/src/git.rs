//! The letters next to file names in the tree, and the bars next to the lines,
//! when the folder happens to be a git repository. Everything git-related is in
//! `uwunotes-git`; these two commands only move it off the async runtime.

use std::path::Path;

use uwunotes_git::{GitHunk, GitStatuses, HeadError, HEAD_TEXT_LIMIT, HEAD_TEXT_TIMEOUT};

/// Git's opinion of `root`, or `null` when there is none to be had.
#[tauri::command]
pub(crate) async fn git_statuses(root: String) -> Option<GitStatuses> {
    tauri::async_runtime::spawn_blocking(move || uwunotes_git::statuses(Path::new(&root)))
        .await
        .ok()
        .flatten()
}

/// What `git diff` has to say about one file, or `null`.
#[tauri::command]
pub(crate) async fn git_file_diff(path: String) -> Option<Vec<GitHunk>> {
    tauri::async_runtime::spawn_blocking(move || uwunotes_git::file_diff(Path::new(&path)))
        .await
        .ok()
        .flatten()
}

/// The file as it was in the last commit, decoded with the encoding the
/// editor uses for it — for "compare with the last git state".
#[tauri::command]
pub(crate) async fn git_head_text(path: String, encoding: String) -> Result<String, HeadError> {
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = uwunotes_git::head_bytes(Path::new(&path), HEAD_TEXT_LIMIT, HEAD_TEXT_TIMEOUT)?;
        let encoding = uwunotes_fs::by_label(&encoding)
            .unwrap_or_else(|| uwunotes_fs::detect(&bytes).encoding);
        let bom = uwunotes_fs::encoding::bom_encoding(&bytes).is_some();
        Ok(uwunotes_fs::decode(&bytes, encoding, bom).0)
    })
    .await
    .map_err(|_| HeadError::Failed)?
}
