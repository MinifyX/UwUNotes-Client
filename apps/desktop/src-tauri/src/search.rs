//! Find in files, streamed, and replace in files.
//!
//! The walk happens on a blocking thread and results go down a channel as they
//! are found, so the panel fills while the search is still running and the
//! window never stops painting. Cancelling by id, and the events themselves,
//! are `uwunotes-search`'s; matches, offsets and previews are `uwunotes-fs`'s.

use tauri::ipc::Channel;
use tauri::State;
use uwunotes_fs::{FsError, ReplaceRequest, ReplaceSummary, SearchRequest};
use uwunotes_search::SearchEvent;

use crate::{AppState, CommandResult};

/// Walks a folder and streams what it finds. Resolves when the walk is over,
/// whether it finished, was cancelled or never started.
#[tauri::command]
pub(crate) async fn search_files(
    state: State<'_, AppState>,
    request: SearchRequest,
    on_event: Channel<SearchEvent>,
) -> CommandResult<()> {
    let id = request.id.clone();
    let cancelled = state.searches.begin(&id);

    let flag = std::sync::Arc::clone(&cancelled);
    let stream = on_event.clone();
    let walk = tauri::async_runtime::spawn_blocking(move || {
        uwunotes_search::run(&request, &flag, |event| {
            // The cancellation flag is what stops a walk; a channel the page
            // has dropped is worth a log line and nothing more.
            if let Err(error) = stream.send(event) {
                tracing::debug!(%error, "search result could not be delivered");
            }
        })
    })
    .await;

    state.searches.finish(&id, &cancelled);

    let outcome = walk.unwrap_or_else(|error| {
        Err(FsError::other(
            None,
            format!("The search thread stopped: {error}"),
        ))
    });

    // The command *also* returns the error, so a caller that would rather
    // branch on the kind than on a string still can.
    if let Err(error) = on_event.send(SearchEvent::done(&outcome)) {
        tracing::debug!(%error, "search summary could not be delivered");
    }

    outcome.map(|_summary| ())
}

/// Stops the search with this id, if it is still walking.
#[tauri::command]
pub(crate) fn cancel_search(state: State<'_, AppState>, id: String) {
    state.searches.cancel(&id);
}

/// Replaces in exactly the files it is given, which are the ones the user has
/// already seen in the results list. The tree is never walked again.
#[tauri::command]
pub(crate) async fn replace_in_files(request: ReplaceRequest) -> CommandResult<ReplaceSummary> {
    tauri::async_runtime::spawn_blocking(move || uwunotes_fs::replace_in_files(&request))
        .await
        .unwrap_or_else(|error| {
            Err(FsError::other(
                None,
                format!("The replace thread stopped: {error}"),
            ))
        })
}
