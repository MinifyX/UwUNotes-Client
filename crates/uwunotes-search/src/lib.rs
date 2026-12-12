//! Find in files as something that runs: what the window hears while a walk is
//! under way, and the cancellation flags that stop one.
//!
//! The walk itself, every match, offset and preview, is `uwunotes-fs`'s. This
//! crate adds the two things a window needs around it: one [`SearchEvent`] per
//! file and a final `done`, and [`Searches`], where starting a second search
//! under the same id cancels the first, which is what typing another character
//! in the search box amounts to.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::Serialize;
use uwunotes_fs::{FsResult, SearchMatch, SearchRequest, SearchSummary};

/// What the window receives while a search runs. One `file` per file with
/// matches, then exactly one `done`: the panel's spinner is cleared by `done`
/// and by nothing else.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SearchEvent {
    File {
        path: String,
        matches: Vec<SearchMatch>,
    },
    Done {
        files: usize,
        matches: usize,
        truncated: bool,
        skipped: usize,
        error: Option<String>,
    },
}

impl SearchEvent {
    /// The `done` for a walk that is over. It goes out even when the walk
    /// failed, because the panel has no other way to learn that it is over.
    pub fn done(outcome: &FsResult<SearchSummary>) -> Self {
        match outcome {
            Ok(summary) => Self::Done {
                files: summary.files,
                matches: summary.matches,
                truncated: summary.truncated,
                skipped: summary.skipped,
                error: None,
            },
            // Zeroes are honest here: the only failures are a pattern or a glob
            // that would not compile, and both are raised before the first file.
            Err(error) => Self::Done {
                files: 0,
                matches: 0,
                truncated: false,
                skipped: 0,
                error: Some(error.to_string()),
            },
        }
    }
}

/// Walks `request.root` and sends a [`SearchEvent::File`] for every file with
/// matches, until the walk ends or `cancelled` is set. Blocks; the `done` is
/// the caller's to send, with [`SearchEvent::done`], once it has also called
/// [`Searches::finish`].
pub fn run(
    request: &SearchRequest,
    cancelled: &AtomicBool,
    mut send: impl FnMut(SearchEvent),
) -> FsResult<SearchSummary> {
    uwunotes_fs::search(
        request,
        |path, matches| send(SearchEvent::File { path, matches }),
        cancelled,
    )
}

/// The cancellation flag of every search that is still walking, by the id the
/// window gave it. An entry outlives its walk by a moment: the search that
/// started it removes its own flag with [`Searches::finish`].
#[derive(Debug, Default)]
pub struct Searches(Mutex<HashMap<String, Arc<AtomicBool>>>);

impl Searches {
    /// A fresh flag for a search under `id`. A second search under the same id
    /// replaces the first: the user typed another character, and the old walk
    /// is now answering a question nobody is asking any more.
    pub fn begin(&self, id: &str) -> Arc<AtomicBool> {
        let cancelled = Arc::new(AtomicBool::new(false));
        if let Some(previous) = self.running().insert(id.to_owned(), Arc::clone(&cancelled)) {
            previous.store(true, Ordering::Relaxed);
        }
        cancelled
    }

    /// Stops the search with this id, if it is still walking.
    ///
    /// The flag stays in the map until the walk comes back and calls
    /// [`Searches::finish`]. Removing it here would leave a second cancel, or
    /// the replacement search's cancel, with nothing to flip.
    pub fn cancel(&self, id: &str) {
        if let Some(flag) = self.running().get(id) {
            flag.store(true, Ordering::Relaxed);
        }
    }

    /// Takes this search's flag out again. Only ever its own: a newer search
    /// may already own the slot, and taking its flag out would leave it
    /// uncancellable.
    pub fn finish(&self, id: &str, cancelled: &Arc<AtomicBool>) {
        let mut running = self.running();
        if running
            .get(id)
            .is_some_and(|current| Arc::ptr_eq(current, cancelled))
        {
            running.remove(id);
        }
    }

    /// A panic in some other thread can poison this lock. The map is a bag of
    /// independent flags with no invariant that could be left half-applied, so
    /// a poisoned one is taken as it is rather than costing the user their
    /// editor.
    fn running(&self) -> MutexGuard<'_, HashMap<String, Arc<AtomicBool>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_search_under_the_same_id_cancels_the_first() {
        let searches = Searches::default();
        let first = searches.begin("panel");
        let second = searches.begin("panel");
        assert!(first.load(Ordering::Relaxed));
        assert!(!second.load(Ordering::Relaxed));

        // The first walk coming back must not take the second one's flag out.
        searches.finish("panel", &first);
        searches.cancel("panel");
        assert!(second.load(Ordering::Relaxed));

        searches.finish("panel", &second);
        assert!(searches.running().is_empty());
    }

    #[test]
    fn cancelling_an_unknown_id_does_nothing() {
        let searches = Searches::default();
        let other = searches.begin("a");
        searches.cancel("b");
        assert!(!other.load(Ordering::Relaxed));
    }

    /// The page switches on `kind`. It and this enum are one contract.
    #[test]
    fn done_serialises_the_way_the_page_reads_it() {
        let done = SearchEvent::done(&Ok(SearchSummary::default()));
        assert_eq!(
            serde_json::to_string(&done).unwrap(),
            r#"{"kind":"done","files":0,"matches":0,"truncated":false,"skipped":0,"error":null}"#
        );
    }
}
