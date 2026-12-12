//! Large files, as the page sees them: an index Rust keeps per path, a few
//! lines at a time, and a search that walks the file on disk.
//!
//! The index lives here and not in the page because it is the whole point:
//! the page never holds more than a screen of a two-gigabyte log. A search
//! works on a copy of the index, so following a growing log is not held up by
//! a long search, and starting a new search cancels the one before.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use tauri::State;
use uwunotes_fs::{FsError, LargeFile, LargeHit, LargeInfo, LargeLine, LargeQuery};

use crate::{sandbox_access, CommandResult};

#[derive(Default)]
pub(crate) struct LargeFiles {
    open: Mutex<HashMap<String, LargeFile>>,
    search: Mutex<Arc<AtomicBool>>,
}

impl LargeFiles {
    fn with<T>(
        &self,
        path: &str,
        work: impl FnOnce(&mut LargeFile) -> CommandResult<T>,
    ) -> CommandResult<T> {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        let file = open.get_mut(path).ok_or_else(|| {
            FsError::other(Some(Path::new(path)), "large file is not open".to_owned())
        })?;
        work(file)
    }
}

/// Opens a large file and counts its first slice.
#[tauri::command(async)]
pub(crate) fn large_open(state: State<'_, LargeFiles>, path: String) -> CommandResult<LargeInfo> {
    let mut file = LargeFile::open(Path::new(&path))?;
    let info = file.index_more()?;
    sandbox_access::remember(Path::new(&path));
    state
        .open
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(path, file);
    Ok(info)
}

/// Counts the next slice, or what a growing log added since the last call.
#[tauri::command(async)]
pub(crate) fn large_index(state: State<'_, LargeFiles>, path: String) -> CommandResult<LargeInfo> {
    state.with(&path, |file| file.index_more())
}

#[tauri::command(async)]
pub(crate) fn large_lines(
    state: State<'_, LargeFiles>,
    path: String,
    first: u64,
    count: usize,
) -> CommandResult<Vec<LargeLine>> {
    // A screen is a few hundred lines; this is only a guard against a page bug.
    let count = count.min(2_000);
    state.with(&path, |file| file.read_lines(first, count))
}

#[tauri::command(async)]
pub(crate) fn large_find(
    state: State<'_, LargeFiles>,
    path: String,
    query: LargeQuery,
    line: u64,
    column: usize,
    backward: bool,
) -> CommandResult<Option<LargeHit>> {
    let cancelled = Arc::new(AtomicBool::new(false));
    let previous = std::mem::replace(
        &mut *state.search.lock().unwrap_or_else(PoisonError::into_inner),
        Arc::clone(&cancelled),
    );
    previous.store(true, Ordering::Relaxed);
    let file = state.with(&path, |file| Ok(file.clone()))?;
    file.find(&query, line, column, backward, &cancelled)
}

#[tauri::command(async)]
pub(crate) fn large_close(state: State<'_, LargeFiles>, path: String) {
    state
        .open
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&path);
}
