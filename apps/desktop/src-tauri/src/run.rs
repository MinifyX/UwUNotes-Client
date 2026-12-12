//! Plugins → Befehl ausführen: a shell command, streamed, and cancellable.
//!
//! Everything with a decision in it — quoting the placeholders, which shell,
//! stopping a whole process tree, capping the output — is in `uwunotes-run`.
//! This module keeps the stop handle of every running command by the id the
//! page gave it, and stops all of them when the app quits.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager as _, State};
use uwunotes_fs::FsError;
use uwunotes_run::{Chunk, Killer, Placeholders, Shell};

use crate::CommandResult;

/// The stop handle of every command that is still running.
#[derive(Default)]
pub(crate) struct Runs(Mutex<HashMap<String, Arc<Killer>>>);

impl Runs {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Arc<Killer>>> {
        // A bag of independent handles; a poisoned lock is taken as it is.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RunRequest {
    id: String,
    command: String,
    shell: Shell,
    /// The file of the active tab, if it has one on disk.
    path: Option<PathBuf>,
    selection: String,
}

/// Output while it runs, then exactly one `done`.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum CommandEvent {
    Output {
        chunks: Vec<Chunk>,
        /// Older output was dropped to stay under the cap.
        dropped: bool,
    },
    Done {
        code: Option<i32>,
        millis: u64,
        cancelled: bool,
    },
}

/// Runs the command in the folder of the file (or the home folder for a
/// buffer that was never saved). Resolves when it has ended. A placeholder
/// that cannot be filled or a shell that will not start is an error, and then
/// no event is sent.
#[tauri::command]
pub(crate) async fn run_command(
    app: AppHandle,
    request: RunRequest,
    on_event: Channel<CommandEvent>,
) -> CommandResult<()> {
    let shell = request.shell.effective();
    let values = Placeholders {
        file: request.path.as_deref(),
        selection: &request.selection,
    };
    let line = uwunotes_run::expand(&request.command, shell, &values)
        .map_err(|error| FsError::other(None, error.to_string()))?;
    let cwd = match request.path.as_deref().and_then(Path::parent) {
        Some(folder) => folder.to_path_buf(),
        None => app
            .path()
            .home_dir()
            .map_err(|error| FsError::other(None, error.to_string()))?,
    };

    let id = request.id;
    let task_app = app.clone();
    let task_id = id.clone();
    let stream = on_event.clone();
    let outcome = tauri::async_runtime::spawn_blocking(move || {
        uwunotes_run::run(
            shell,
            &line,
            &cwd,
            |killer| {
                task_app.state::<Runs>().lock().insert(task_id, killer);
            },
            |chunks, dropped| {
                if let Err(error) = stream.send(CommandEvent::Output { chunks, dropped }) {
                    tracing::debug!(%error, "command output could not be delivered");
                }
            },
        )
    })
    .await;
    app.state::<Runs>().lock().remove(&id);

    let finished = outcome
        .map_err(|error| FsError::other(None, format!("The command thread stopped: {error}")))?
        .map_err(|error| FsError::other(None, format!("The shell did not start: {error}")))?;
    if let Err(error) = on_event.send(CommandEvent::Done {
        code: finished.code,
        millis: finished.millis,
        cancelled: finished.cancelled,
    }) {
        tracing::debug!(%error, "command result could not be delivered");
    }
    Ok(())
}

/// Stops the command with this id and everything it started.
#[tauri::command]
pub(crate) fn cancel_command(runs: State<'_, Runs>, id: String) {
    if let Some(killer) = runs.lock().get(&id) {
        killer.kill();
    }
}

/// On quit: nothing the editor started outlives it.
pub(crate) fn stop_all(app: &AppHandle) {
    if let Some(runs) = app.try_state::<Runs>() {
        for killer in runs.lock().values() {
            killer.kill();
        }
    }
}
