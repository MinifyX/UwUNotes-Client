//! The start-up probe: how long until the window shows the file.
//!
//! Off unless `UWUNOTES_STARTUP_PROBE` names a file. Then the page reports its
//! marks once the first file is on screen, this appends them as one JSON line
//! next to when the Rust side began, and the process ends — `scripts/bench-startup.mjs`
//! starts the editor again and again and reads the lines back.

use std::io::Write;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

static MAIN_STARTED: OnceLock<f64> = OnceLock::new();
static SETUP_BEGAN: OnceLock<f64> = OnceLock::new();
static SETUP_DONE: OnceLock<f64> = OnceLock::new();

fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |elapsed| elapsed.as_secs_f64() * 1000.0)
}

/// First thing in `run`, so the loader's share is the gap before it.
pub fn mark_main() {
    MAIN_STARTED.get_or_init(now_ms);
}

/// Start of Tauri's `setup`: the plugins are in, the window is not yet.
pub fn mark_setup_begin() {
    SETUP_BEGAN.get_or_init(now_ms);
}

/// End of Tauri's `setup`: what is left before the page is the WebView itself.
pub fn mark_setup() {
    SETUP_DONE.get_or_init(now_ms);
}

/// Wall-clock milliseconds since the epoch, by mark name, from the page.
#[tauri::command]
pub fn startup_probe(marks: std::collections::BTreeMap<String, f64>) {
    let Some(path) = std::env::var_os("UWUNOTES_STARTUP_PROBE") else {
        return;
    };
    let line = serde_json::json!({
        "main": MAIN_STARTED.get().copied().unwrap_or(0.0),
        "setupBegin": SETUP_BEGAN.get().copied().unwrap_or(0.0),
        "setup": SETUP_DONE.get().copied().unwrap_or(0.0),
        "probe": now_ms(),
        "marks": marks,
    });
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(file, "{line}");
    }
    // Not `AppHandle::exit`: that would go through the close guard, and a
    // measurement run has nothing to save.
    std::process::exit(0);
}
