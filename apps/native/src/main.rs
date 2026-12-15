// A release build is a window, not a console program: no black box beside it on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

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

mod find;
mod instance;
mod menus;
mod notes;
mod plugins;
mod remote_ui;
mod search_ui;
mod session;
mod settings;
mod settings_window;
mod update;

mod nyu_files {
    include!(concat!(env!("OUT_DIR"), "/nyu_files.rs"));
}

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui_kit::*;
use uwunotes_session::SessionStore;

use crate::menus::{Quit, SetAppearance, SetNyu, SetUiScale, ToggleLineNumbers, ToggleSoftWrap, ZoomIn, ZoomOut, ZoomReset};
use crate::notes::Notes;
use crate::settings::AppSettings;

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
    probe_mark("loaded");
    app.run(move |cx| {
        probe_mark("app");
        // Our fonts on the kit's theme before its init: with the default
        // monospace family there, init checks it is installed by resolving a
        // family that cannot exist, and that first fallback lookup costs ~60 ms
        // on Windows (DirectWrite). uwu_gpui::init sets the same names anyway.
        let mut theme = gpui_kit::component::Theme::default();
        theme.font_family = uwu_gpui::SANS.into();
        theme.mono_font_family = uwu_gpui::MONO.into();
        cx.set_global(theme);
        gpui_kit::init(cx);
        probe_mark("kit");
        // UwUSuite theme, fonts and the kit's widgets in UwU colours.
        uwu_gpui::init(cx);
        probe_mark("uwu");
        uwu_gpui::nyu::set_mode(settings.value.nyu.to_uwu(), cx);
        // The painted poses are private: a `nyu/` folder beside the executable
        // wins (to try new ones), else those a release build embedded
        // (build.rs, UWUNOTES_NYU_DIR); with neither there is simply no Nyu.
        let beside = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join("nyu")));
        let poses = match beside.filter(|dir| dir.is_dir()) {
            Some(dir) => Some(uwu_gpui::NyuPoses::dir(dir)),
            None if nyu_files::EMBEDDED => Some(uwu_gpui::NyuPoses::embedded(nyu_files::file)),
            // No poses: draw no Nyu rather than her dashed outline.
            None => Some(uwu_gpui::NyuPoses::dir(PathBuf::new())),
        };
        if let Some(poses) = poses {
            uwu_gpui::nyu::set_poses(poses.app(uwu_gpui::NyuPose::Notiz), cx);
        }
        cx.set_global(settings);
        menus::bind_keys(cx);
        plugins::bind_keys(cx);
        uwunotes_editor::view::init(cx);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.on_action(|_: &ToggleSoftWrap, cx| AppSettings::update(cx, |s| s.soft_wrap = !s.soft_wrap));
        cx.on_action(|_: &ToggleLineNumbers, cx| AppSettings::update(cx, |s| s.line_numbers = !s.line_numbers));
        cx.on_action(|action: &SetAppearance, cx| AppSettings::update(cx, |s| s.appearance = action.0));
        cx.on_action(|action: &SetNyu, cx| AppSettings::update(cx, |s| s.nyu = action.0));
        cx.on_action(|action: &SetUiScale, cx| {
            AppSettings::update(cx, |s| s.ui_scale = action.0);
            cx.refresh_windows();
        });
        let zoom = |cx: &App| cx.try_global::<notes::EditorZoom>().map_or(100, |z| z.0);
        cx.on_action(move |_: &ZoomIn, cx| notes::set_zoom(notes::zoom_step(zoom(cx), true), cx));
        cx.on_action(move |_: &ZoomOut, cx| notes::set_zoom(notes::zoom_step(zoom(cx), false), cx));
        cx.on_action(|_: &ZoomReset, cx| notes::set_zoom(100, cx));

        // Off the Mac the window draws its own title bar (notes.rs), as the
        // Tauri version did; macOS keeps the system's.
        let base = if cfg!(target_os = "macos") {
            WindowOptions::default()
        } else {
            gpui_kit::component::TitleBar::window_options()
        };
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(1000.), px(700.)), cx)),
            ..base
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            probe_mark("window");
            let notes = cx.new(|cx| Notes::new(store, restored, paths, inbox, probe, window, cx));
            // Closing the window ends the app: there is nothing to ask, every
            // tab is already safe, and nothing should stay in the background.
            probe_mark("built");
            window.on_window_should_close(cx, |_, cx| {
                cx.quit();
                true
            });
            notes
        })
        .detach_and_log_err(cx);
    });
}
