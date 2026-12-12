//! The Tauri host.
//!
//! Thin on purpose. Every command in here unpacks its IPC arguments, calls one
//! function in `uwunotes-fs` or `uwunotes-session`, and hands the answer back.
//! The decisions — which encoding a file is in, which bytes go to disk, which
//! files a search walks — all live in the crates, where they can be tested
//! without a window.
//!
//! - [`files`] — reading, writing, the file tree, the recycle bin
//! - [`dialogs`] — the native open and save pickers
//! - [`search`] — find in files, streamed, and replace in files
//! - [`session`] — what was open last time, the drafts beside it, the note trash
//! - [`history`] — Zeitreise, the automatic versions of every file and note
//! - [`run`] — Plugins → Befehl ausführen, a shell command streamed and cancellable
//! - [`git`] — the letters next to file names, when the folder is a repository
//! - [`fonts`] — the font families installed here, for the editor's font picker
//! - [`system`] — version, links out of the app, and Windows DLL hygiene
//! - [`updates`] — whether there is a newer UwUNotes, and installing it; only
//!   in builds with the `self-update` feature, which the Mac App Store's is not
//! - [`menu`] — the macOS menu bar, built from what the page sends
//! - [`quit`] — quitting from the Dock or at logout saves first, on macOS
//! - [`opened`] — files the system asks the editor to open ("Open with")
//! - [`startup`] — the start-up probe `scripts/bench-startup.mjs` measures with
//! - [`sandbox_access`] — the Mac App Store sandbox's bookmarks, so the last
//!   session's files open again after a restart
//!
//! What this layer deliberately does not do: anything worth a unit test. A
//! command that grows a second `if` has grown logic, and that logic belongs in
//! a crate.

mod dialogs;
mod files;
mod fonts;
mod git;
mod history;
mod large;
mod menu;
mod opened;
mod quit;
mod raw_ipc;
mod run;
mod sandbox_access;
mod search;
mod session;
mod startup;
mod system;
#[cfg(feature = "self-update")]
mod updates;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use tauri::Manager as _;
use uwunotes_fs::FsError;
use uwunotes_session::SessionStore;

/// Every command fails the same way, because the page has exactly one error
/// shape to read: `ApiError` in `lib/api.ts`.
pub(crate) type CommandResult<T> = Result<T, FsError>;

pub(crate) struct AppState {
    /// The session file and the drafts beside it. Behind an `Arc` because
    /// saving one happens on a blocking thread, which cannot borrow `State`.
    pub session: Arc<SessionStore>,
    /// Where that store lives. Only [`system::app_info`] reads it, so the user
    /// can find their own session file without being told to guess.
    pub config_directory: PathBuf,
    /// The cancellation flag of every search that is still walking, by the id
    /// the page gave it. An entry outlives its walk by a moment: the command
    /// that started it removes its own flag when the thread comes back.
    pub searches: Mutex<HashMap<String, Arc<AtomicBool>>>,
}

pub fn run() {
    startup::mark_main();
    system::restrict_dll_search();

    tracing_subscriber::fmt()
        .with_env_filter(
            std::env::var("UWUNOTES_LOG").unwrap_or_else(|_| "uwunotes=debug,warn".to_owned()),
        )
        .init();

    let builder = tauri::Builder::default();
    // First, so a second start is turned away before it builds anything: its
    // files open as tabs in the window already there. Not with UWUNOTES_DIR,
    // which exists to run a second editor beside the one the user works in.
    #[cfg(any(windows, target_os = "linux"))]
    let builder = if std::env::var_os("UWUNOTES_DIR").is_none() {
        builder.plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            opened::receive_args(app, args, std::path::Path::new(&cwd));
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
    } else {
        builder
    };
    let builder = builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init());
    // The updater plugin registers commands of its own, and none of them are
    // in `capabilities/default.json` — so the page cannot reach them, and the
    // feed address stays where it is configured instead of becoming something
    // the window could be talked into changing.
    #[cfg(feature = "self-update")]
    let builder = builder.plugin(tauri_plugin_updater::Builder::new().build());

    let app = builder
        // Only macOS ever has a native menu (see `menu.rs`), but forwarding a
        // click is the same everywhere.
        .on_menu_event(|app, event| menu::forward(app, &event))
        .setup(|app| {
            startup::mark_setup_begin();
            // %APPDATA%\app.uwunotes.desktop on Windows. UWUNOTES_DIR points
            // somewhere else, so trying things out never touches the session
            // the user actually works in.
            let directory = match std::env::var_os("UWUNOTES_DIR") {
                Some(path) => PathBuf::from(path),
                None => app.path().app_data_dir()?,
            };
            tracing::info!(path = %directory.display(), "session directory");
            // Before the page loads and asks for the files of the last session.
            sandbox_access::restore(&directory);
            // Next to the session, so UWUNOTES_DIR moves the versions too.
            app.manage(run::Runs::default());
            app.manage(history::History::new(uwunotes_history::HistoryStore::new(
                directory.join("history"),
            )));

            app.manage(large::LargeFiles::default());
            app.manage(AppState {
                session: Arc::new(SessionStore::new(&directory)),
                config_directory: directory,
                searches: Mutex::new(HashMap::new()),
            });
            // Its own state rather than a field on `AppState`: nothing else in
            // the app has anything to say about updates, and the type it holds
            // belongs to the updater plugin.
            #[cfg(feature = "self-update")]
            app.manage(updates::Updates::default());
            quit::install(app.handle());
            // "Open with" on Windows and Linux: the files are on our own
            // command line. The page collects them once it is up.
            if let Ok(cwd) = std::env::current_dir() {
                opened::receive_args(app.handle(), std::env::args_os(), &cwd);
            }
            startup::mark_setup();
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            files::read_text_file,
            files::write_text_file,
            files::file_status,
            files::list_dir,
            files::create_dir,
            files::create_file,
            files::rename_path,
            files::trash_path,
            files::path_info,
            files::join_path,
            files::hash_text,
            files::hash_file,
            files::read_bytes,
            files::encode_text,
            large::large_open,
            large::large_index,
            large::large_lines,
            large::large_find,
            large::large_close,
            dialogs::pick_files,
            dialogs::pick_save_path,
            dialogs::pick_folder,
            search::search_files,
            search::cancel_search,
            search::replace_in_files,
            run::run_command,
            run::cancel_command,
            session::load_session,
            session::save_session,
            session::write_draft,
            session::read_draft,
            session::drop_draft,
            history::history_snapshot,
            history::history_snapshot_files,
            history::history_list,
            history::history_read,
            history::history_delete,
            history::history_clear,
            history::history_move,
            history::history_maintain,
            history::history_stats,
            session::trash_note,
            session::list_trash,
            session::read_trash,
            session::delete_trash,
            session::empty_trash,
            git::git_statuses,
            git::git_file_diff,
            git::git_head_text,
            system::app_info,
            system::open_external,
            system::reveal_in_file_manager,
            system::print_page,
            system::update_channel,
            system::npp_config_dir,
            fonts::system_fonts,
            opened::take_opened_paths,
            #[cfg(feature = "self-update")]
            updates::check_for_update,
            #[cfg(feature = "self-update")]
            updates::install_update,
            menu::set_app_menu,
            quit::finish_quit,
            startup::startup_probe,
        ])
        .build(tauri::generate_context!())
        .expect("failed to start UwUNotes");

    app.run(|app, event| {
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::Opened { urls } = &event {
            opened::receive(app, urls);
        }
        if let tauri::RunEvent::Exit = event {
            run::stop_all(app);
        }
    });
}
