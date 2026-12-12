//! The letters next to file names in the tree, and the bars next to the lines,
//! when the folder happens to be a git repository. Everything git-related is in
//! `uwunotes-git`; these two commands only move it off the async runtime.

use std::path::Path;

use uwunotes_git::{GitHunk, GitStatuses};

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
