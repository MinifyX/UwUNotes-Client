//! UwUNotes, native.
//!
//! One window with tabs, the classic menu bar and settings. Every tab, saved or
//! not, survives a restart and a crash (`session`), a second start hands its
//! files to the running window (`instance`), and nothing keeps running in the
//! background once the window is closed.
//!
//! `UWUNOTES_STARTUP_PROBE` makes it write its marks and memory as one JSON
//! line once the file is on screen, and quit; `scripts/bench-native.mjs` runs
//! it repeatedly. A probe run leaves the user's session and settings alone.

mod instance;
mod menus;
mod notes;
mod session;
mod settings;
mod settings_window;

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui_kit::*;
use uwunotes_session::SessionStore;

use crate::menus::{Quit, SetAppearance, SetNyu, ToggleLineNumbers, ToggleSoftWrap};
use crate::notes::Notes;
use crate::settings::AppSettings;

<<<<<<< HEAD
=======
/// Named moments of the start, written with the probe report.
static MARKS: std::sync::Mutex<Vec<(&str, f64)>> = std::sync::Mutex::new(Vec::new());

pub fn probe_mark(name: &'static str) {
    if let Ok(mut marks) = MARKS.lock() {
        marks.push((name, now_ms()));
    }
}

pub fn probe_marks() -> serde_json::Value {
    let marks = MARKS.lock().map(|m| m.clone()).unwrap_or_default();
    serde_json::Value::Object(marks.into_iter().map(|(k, v)| (k.to_owned(), v.into())).collect())
}

>>>>>>> origin/feat/native-shell
pub fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |elapsed| elapsed.as_secs_f64() * 1000.0)
}

fn main() {
    let main_ms = now_ms();
    let probe = std::env::var_os("UWUNOTES_STARTUP_PROBE").map(|p| (PathBuf::from(p), main_ms));
    let cwd = std::env::current_dir().unwrap_or_default();
    let paths = uwunotes_opened::paths_from_args(std::env::args_os(), &cwd);

    // The probe measures a cold start with one file: no session, no settings,
    // no handing over to a window that happens to be open.
    let directory = if probe.is_some() { None } else { session::data_directory() };
    let (sender, inbox) = async_channel::unbounded();
    if let Some(directory) = &directory {
        if instance::claim(directory, &paths, sender.clone()) {
            return;
        }
    }

    let store = directory.as_ref().map(|d| SessionStore::new(d.join("session")));
    // The Tauri version's tabs come along once, on the first native start.
    let restored = store.as_ref().and_then(|store| {
        session::restore(store).or_else(|| {
            let tauri = session::tauri_directory()?;
            session::restore(&SessionStore::new(tauri)).map(|mut r| {
                r.complete = false; // its drafts are not ours to prune
                r
            })
        })
    });
    let settings = AppSettings::load(directory.as_deref());

    let app = gpui_kit::application().with_assets(uwu_gpui::Assets);
    // macOS: "Open with", a double-click in Finder, a file dropped on the Dock.
    app.on_open_urls(move |urls| {
        let paths = uwunotes_opened::paths_from_args(std::iter::once(String::new()).chain(urls), &cwd);
        sender.send_blocking(paths).ok();
    });
<<<<<<< HEAD
    app.run(move |cx| {
        gpui_kit::init(cx);
        // UwUSuite theme, fonts and the kit's widgets in UwU colours.
        uwu_gpui::init(cx);
        cx.set_global(settings);
        menus::bind_keys(cx);
        uwunotes_editor::view::init(cx);
=======
    probe_mark("loaded");
    app.run(move |cx| {
        probe_mark("app");
        gpui_kit::init(cx);
        // UwUSuite theme, fonts and the kit's widgets in UwU colours.
        uwu_gpui::init(cx);
        probe_mark("uwu");
        cx.set_global(settings);
        menus::bind_keys(cx);
>>>>>>> origin/feat/native-shell
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.on_action(|_: &ToggleSoftWrap, cx| AppSettings::update(cx, |s| s.soft_wrap = !s.soft_wrap));
        cx.on_action(|_: &ToggleLineNumbers, cx| AppSettings::update(cx, |s| s.line_numbers = !s.line_numbers));
        cx.on_action(|action: &SetAppearance, cx| AppSettings::update(cx, |s| s.appearance = action.0));
        cx.on_action(|action: &SetNyu, cx| AppSettings::update(cx, |s| s.nyu = action.0));

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(1000.), px(700.)), cx)),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
<<<<<<< HEAD
            let notes = cx.new(|cx| Notes::new(store, restored, paths, inbox, probe, window, cx));
            // Closing the window ends the app: there is nothing to ask, every
            // tab is already safe, and nothing should stay in the background.
=======
            probe_mark("window");
            let notes = cx.new(|cx| Notes::new(store, restored, paths, inbox, probe, window, cx));
            // Closing the window ends the app: there is nothing to ask, every
            // tab is already safe, and nothing should stay in the background.
            probe_mark("built");
>>>>>>> origin/feat/native-shell
            window.on_window_should_close(cx, |_, cx| {
                cx.quit();
                true
            });
            notes
        })
        .detach_and_log_err(cx);
    });
}
