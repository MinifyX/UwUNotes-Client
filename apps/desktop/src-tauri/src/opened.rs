//! Files the system asks the editor to open: "Open with UwUNotes" in Finder,
//! Explorer or the Linux file manager, a double-click on a text file UwUNotes
//! is the default app for, a file dropped on the Dock icon.
//!
//! macOS delivers those as an event, Windows and Linux on the command line —
//! of this start ([`receive_args`] from `setup`), or of a second start that the
//! single-instance plugin hands to the window already open. Either way they
//! often arrive before the page has loaded: on a cold start the file is the
//! reason the app is starting at all. So the paths wait in `uwunotes-opened`, the
//! page is told there are some, and it collects them with
//! [`take_opened_paths`] when it is ready: on its first render and on every
//! `open-paths` event after that. Collecting empties the list, so a path that
//! arrives while the page is just starting up is opened once, not twice.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// What the page listens for. No payload: the paths come from
/// [`take_opened_paths`], which is the one place they leave this module.
const EVENT: &str = "open-paths";

/// Takes the files the system asked to open, from `RunEvent::Opened`.
#[cfg(target_os = "macos")]
pub(crate) fn receive(app: &tauri::AppHandle, urls: &[tauri::Url]) {
    let paths: Vec<PathBuf> = urls
        .iter()
        .filter_map(|url| url.to_file_path().ok())
        .collect();
    for path in &paths {
        // The sandbox lets the app in for this run because the user chose the
        // file; a bookmark keeps it in on the next.
        crate::sandbox_access::remember(path);
    }
    hand_over(app, paths);
}

/// Takes the files from a command line: `uwunotes.exe "C:\notes\a.txt"` from
/// Explorer, `Exec=uwunotes %F` from a desktop entry. `args` includes the
/// program itself, as `std::env::args_os` and the single-instance plugin both
/// give it; `cwd` is the folder that start was made in, for relative paths.
pub(crate) fn receive_args<I, S>(app: &tauri::AppHandle, args: I, cwd: &Path)
where
    I: IntoIterator<Item = S>,
    S: Into<OsString>,
{
    hand_over(app, uwunotes_opened::paths_from_args(args, cwd));
}

fn hand_over(app: &tauri::AppHandle, paths: Vec<PathBuf>) {
    use tauri::Emitter as _;

    if paths.is_empty() {
        return;
    }
    uwunotes_opened::push(paths);
    if let Err(error) = app.emit(EVENT, ()) {
        tracing::warn!(%error, "the page could not be told about opened files");
    }
}

/// The files waiting to be opened, oldest first. Empty almost always.
#[tauri::command]
pub(crate) fn take_opened_paths() -> Vec<String> {
    uwunotes_opened::take_opened_paths()
}
