//! The user's settings: one small JSON file beside the session, and a GPUI
//! global so the window, the menus and the settings window all read the same.

use std::path::{Path, PathBuf};

use gpui_kit::{App, BorrowAppContext as _, Global};
use serde::{Deserialize, Serialize};

const FILE: &str = "settings.json";

/// How present Nyu is. `Quiet` is the default: only calm moments (an empty
/// note), still and never in the way. Stored here because uwu-gpui leaves
/// storing it to the app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NyuMode {
    Normal,
    #[default]
    Quiet,
    Off,
}

impl NyuMode {
    /// The suite's Nyu decides what each mode shows (uwu-gpui `nyu`).
    pub fn to_uwu(self) -> uwu_gpui::NyuMode {
        match self {
            Self::Normal => uwu_gpui::NyuMode::Normal,
            Self::Quiet => uwu_gpui::NyuMode::Ruhig,
            Self::Off => uwu_gpui::NyuMode::Aus,
        }
    }

    pub const ALL: [(Self, &'static str); 3] = [(Self::Normal, "Normal"), (Self::Quiet, "Ruhig"), (Self::Off, "Aus")];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    pub const ALL: [(Self, &'static str); 3] = [(Self::System, "Wie das System"), (Self::Light, "Hell"), (Self::Dark, "Dunkel")];
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub nyu: NyuMode,
    pub appearance: Appearance,
    pub soft_wrap: bool,
    pub line_numbers: bool,
    /// Ask before closing a tab whose changes were never saved. Off, the text
    /// goes to the trash like everything else that is closed.
    pub confirm_close: bool,
    /// Which plugins are on, and what they remember.
    pub plugins: crate::plugins::PluginSettings,
    /// Size of the whole window's text and chrome, in percent (Ansicht › Oberflächengröße).
    pub ui_scale: u32,
}

/// The UI sizes on offer. 100 % is sized against UwUMail (Mini, 15.12.: 1.0.2 was far too small).
pub const UI_SCALES: [u32; 6] = [90, 100, 115, 125, 150, 175];

impl Default for Settings {
    fn default() -> Self {
        Self {
            nyu: NyuMode::default(),
            appearance: Appearance::default(),
            soft_wrap: false,
            line_numbers: true,
            confirm_close: true,
            plugins: Default::default(),
            ui_scale: 100,
        }
    }
}

/// The settings plus where they live. `None` in the startup probe, which must
/// not touch the user's files.
pub struct AppSettings {
    pub value: Settings,
    file: Option<PathBuf>,
}

impl Global for AppSettings {}

impl AppSettings {
    /// A file that is missing or unreadable gives the defaults: a broken
    /// settings file must never cost the user a start.
    pub fn load(directory: Option<&Path>) -> Self {
        let file = directory.map(|d| d.join(FILE));
        let value = file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Self { value, file }
    }

    pub fn get(cx: &App) -> &Settings {
        &cx.global::<Self>().value
    }

    /// Changes, saves and tells every observer (window, menus).
    pub fn update(cx: &mut App, change: impl FnOnce(&mut Settings)) {
        cx.update_global::<Self, _>(|this, _| {
            change(&mut this.value);
            if let Some(file) = &this.file {
                let json = serde_json::to_vec_pretty(&this.value).unwrap_or_default();
                if let Err(error) = uwunotes_fs::write_atomic(file, &json) {
                    eprintln!("uwunotes: settings not saved: {error}");
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nyu_is_quiet_unless_asked_otherwise() {
        assert_eq!(Settings::default().nyu, NyuMode::Quiet);
        assert_eq!(NyuMode::Quiet.to_uwu(), uwu_gpui::NyuMode::Ruhig);
    }

    #[test]
    fn a_broken_or_partial_file_falls_back_field_by_field() {
        let directory = tempfile::tempdir().unwrap();
        assert_eq!(AppSettings::load(Some(directory.path())).value, Settings::default());
        std::fs::write(directory.path().join(FILE), r#"{"nyu":"off"}"#).unwrap();
        let loaded = AppSettings::load(Some(directory.path())).value;
        assert_eq!(loaded.nyu, NyuMode::Off);
        assert!(loaded.line_numbers);
        std::fs::write(directory.path().join(FILE), "{nope").unwrap();
        assert_eq!(AppSettings::load(Some(directory.path())).value, Settings::default());
    }
}
