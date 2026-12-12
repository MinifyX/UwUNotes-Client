//! UwUNotes, native: the first cut.
//!
//! One window, the menu bar, one editor, open and save through `uwunotes-fs`.
//! It exists to answer one question before anything else is built on GPUI:
//! does it start fast enough? `UWUNOTES_STARTUP_PROBE` makes it write its
//! marks and memory as one JSON line once the file is on screen, and quit;
//! `scripts/bench-native.mjs` runs it repeatedly.

// No console window behind the editor on Windows.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod update;

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui_kit::component::input::{Editor, EditorState};
use gpui_kit::component::menu::AppMenuBar;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Theme, ThemeMode, ThemeSet};
use std::rc::Rc;
use gpui_kit::*;
use uwunotes_fs::read::{read_file, FileStamp};
use uwunotes_fs::write::write_file;

actions!(uwunotes, [Open, Save, Quit, CheckUpdates, InstallUpdate]);

fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |elapsed| elapsed.as_secs_f64() * 1000.0)
}

/// What saving needs to put the file back the way it was read.
struct OnDisk {
    path: PathBuf,
    encoding: String,
    bom: bool,
    eol: uwunotes_fs::encoding::Eol,
    stamp: FileStamp,
}

struct Notes {
    menu_bar: Entity<AppMenuBar>,
    editor: Entity<EditorState>,
    file: Option<OnDisk>,
    status: SharedString,
    probe: Option<(PathBuf, f64)>,
    /// A newer version the feed offered, until it is installed.
    offer: Option<uwunotes_update::feed::Offer>,
}

impl Notes {
    fn new(path: Option<PathBuf>, main_ms: f64, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| EditorState::new(window, cx).line_number(true));
        let mut this = Self {
            menu_bar: AppMenuBar::new(cx),
            editor,
            file: None,
            status: "Neu".into(),
            probe: std::env::var_os("UWUNOTES_STARTUP_PROBE").map(|p| (PathBuf::from(p), main_ms)),
            offer: None,
        };
        // Quietly, once per start; never during a startup measurement.
        if this.probe.is_none() {
            this.look_for_update(false, cx);
        }
        if let Some(path) = path {
            this.load(path, window, cx);
        }
        this
    }

    fn load(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        match read_file(&path, None) {
            Ok(loaded) => {
                let extension = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("text")
                    .to_owned();
                let text = loaded.text;
                self.editor = cx.new(|cx| {
                    EditorState::new(window, cx)
                        .line_number(true)
                        .language(extension)
                        .default_value(text)
                });
                self.status = format!("{} · {}", path.display(), loaded.encoding).into();
                self.file = Some(OnDisk {
                    path,
                    encoding: loaded.encoding,
                    bom: loaded.bom,
                    eol: loaded.eol,
                    stamp: loaded.stamp,
                });
                window.set_window_title(&self.title());
            }
            Err(error) => self.status = format!("Öffnen fehlgeschlagen: {error}").into(),
        }
        cx.notify();
    }

    fn title(&self) -> String {
        match &self.file {
            Some(file) => format!(
                "{} – UwUNotes",
                file.path.file_name().map_or_else(Default::default, |n| n.to_string_lossy())
            ),
            None => "UwUNotes".to_owned(),
        }
    }

    fn open(&mut self, _: &Open, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(mut picked))) = paths.await {
                if let Some(path) = picked.pop() {
                    this.update_in(cx, |this, window, cx| this.load(path, window, cx)).ok();
                }
            }
        })
        .detach();
    }

    fn save(&mut self, _: &Save, _: &mut Window, cx: &mut Context<Self>) {
        let Some(file) = self.file.as_mut() else {
            self.status = "Speichern unter… kommt im nächsten Schritt".into();
            cx.notify();
            return;
        };
        let text = self.editor.read(cx).value();
        match write_file(&file.path, &text, &file.encoding, file.bom, file.eol, Some(file.stamp), false) {
            Ok(stamp) => {
                file.stamp = stamp;
                self.status = format!("Gespeichert · {}", file.path.display()).into();
            }
            Err(error) => self.status = format!("Speichern fehlgeschlagen: {error}").into(),
        }
        cx.notify();
    }

    /// Asks the feed in the background. `asked`: the user chose the menu item,
    /// so "up to date" and failures are said too, not only an offer.
    fn look_for_update(&mut self, asked: bool, cx: &mut Context<Self>) {
        let task = cx.background_spawn(async { update::check() });
        cx.spawn(async move |this, cx| {
            let found = task.await;
            this.update(cx, |this, cx| {
                match found {
                    Ok(Some(offer)) => {
                        this.status = format!(
                            "UwUNotes {} ist da · Hilfe › Update installieren",
                            offer.version
                        )
                        .into();
                        this.offer = Some(offer);
                    }
                    Ok(None) if asked => this.status = "UwUNotes ist aktuell".into(),
                    Err(error) if asked => {
                        this.status = format!("Keine Antwort vom Update-Server: {error}").into()
                    }
                    _ => return,
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn check_updates(&mut self, _: &CheckUpdates, _: &mut Window, cx: &mut Context<Self>) {
        self.status = "Suche nach Updates…".into();
        cx.notify();
        self.look_for_update(true, cx);
    }

    fn install_update(&mut self, _: &InstallUpdate, window: &mut Window, cx: &mut Context<Self>) {
        let Some(offer) = self.offer.clone() else {
            return self.check_updates(&CheckUpdates, window, cx);
        };
        self.status = format!("Lade UwUNotes {} …", offer.version).into();
        cx.notify();
        let task = cx.background_spawn(async move { update::install(&offer) });
        cx.spawn(async move |this, cx| {
            match task.await {
                // The setup or the new copy takes over once this one is gone.
                Ok(()) => cx.update(|cx| cx.quit()),
                Err(error) => {
                    this.update(cx, |this, cx| {
                        this.status = format!("Update fehlgeschlagen: {error}").into();
                        cx.notify();
                    })
                    .ok();
                }
            }
        })
        .detach();
    }

    /// After the first frame with the file in it: report and quit.
    fn report_once(&mut self, window: &mut Window) {
        let Some((probe, main_ms)) = self.probe.take() else { return };
        window.on_next_frame(move |_, cx| {
            let memory = memory_stats::memory_stats().map_or(0, |m| m.physical_mem);
            let line = serde_json::json!({ "main": main_ms, "painted": now_ms(), "memory": memory });
            let _ = std::fs::write(probe, format!("{line}\n"));
            cx.quit();
        });
    }
}

impl Render for Notes {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.report_once(window);
        let theme = cx.theme();
        let (background, foreground, muted, border) =
            (theme.background, theme.foreground, theme.muted_foreground, theme.border);
        v_flex()
            .size_full()
            .bg(background)
            .text_color(foreground)
            .on_action(cx.listener(Self::open))
            .on_action(cx.listener(Self::save))
            .on_action(cx.listener(Self::check_updates))
            .on_action(cx.listener(Self::install_update))
            .child(self.menu_bar.clone())
            .child(div().flex_1().min_h_0().child(Editor::new(&self.editor).h_full().bordered(false)))
            .child(
                h_flex()
                    .px_2()
                    .py_1()
                    .text_xs()
                    .text_color(muted)
                    .border_t_1()
                    .border_color(border)
                    .child(self.status.clone()),
            )
    }
}

fn menus() -> Vec<Menu> {
    vec![
        Menu {
            name: "Datei".into(),
            items: vec![
                MenuItem::action("Öffnen…", Open),
                MenuItem::action("Speichern", Save),
                MenuItem::separator(),
                MenuItem::action("Beenden", Quit),
            ],
            disabled: false,
        },
        Menu { name: "Bearbeiten".into(), items: vec![], disabled: false },
        Menu { name: "Suchen".into(), items: vec![], disabled: false },
        Menu { name: "Plugins".into(), items: vec![], disabled: false },
        Menu {
            name: "Hilfe".into(),
            items: vec![
                MenuItem::action("Nach Updates suchen…", CheckUpdates),
                MenuItem::action("Update installieren", InstallUpdate),
            ],
            disabled: false,
        },
    ]
}

/// UwUSuite-Design 2.1, generated by `scripts/native-theme.mjs`.
fn apply_uwusuite_theme(cx: &mut App) {
    let set: ThemeSet = serde_json::from_str(include_str!("../assets/uwusuite-theme.json"))
        .expect("the bundled theme is valid");
    for config in set.themes {
        let config = Rc::new(config);
        let theme = Theme::global_mut(cx);
        if config.mode.is_dark() {
            theme.dark_theme = config;
        } else {
            theme.light_theme = config;
        }
    }
    let mode = match cx.window_appearance() {
        WindowAppearance::Dark | WindowAppearance::VibrantDark => ThemeMode::Dark,
        _ => ThemeMode::Light,
    };
    Theme::change(mode, None, cx);
}

fn main() {
    let main_ms = now_ms();
    let path = std::env::args_os().skip(1).find(|a| !a.to_string_lossy().starts_with('-')).map(PathBuf::from);

    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        apply_uwusuite_theme(cx);
        // `secondary-` needs the OS passed in, which `KeyBinding::new` does not do.
        #[cfg(target_os = "macos")]
        let keys = ["cmd-o", "cmd-s", "cmd-q"];
        #[cfg(not(target_os = "macos"))]
        let keys = ["ctrl-o", "ctrl-s", "ctrl-q"];
        cx.bind_keys([
            KeyBinding::new(keys[0], Open, None),
            KeyBinding::new(keys[1], Save, None),
            KeyBinding::new(keys[2], Quit, None),
        ]);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.set_menus(menus());

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(1000.), px(700.)), cx)),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            window.set_window_title("UwUNotes");
            cx.new(|cx| Notes::new(path, main_ms, window, cx))
        })
        .detach_and_log_err(cx);
    });
}
