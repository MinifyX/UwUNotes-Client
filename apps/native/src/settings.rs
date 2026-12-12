//! The user's settings: one small JSON file beside the session, and a GPUI
//! global so the window, the menus and the settings window all read the same.

use std::path::{Path, PathBuf};

use gpui_kit::{App, BorrowAppContext as _, Global};
use serde::{Deserialize, Serialize};

const FILE: &str = "settings.json";

/// How present Nyu is. `Quiet` is the default: Nyu only reacts in calm moments
/// (a save, an empty window, a long search) and never talks or gets in the way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NyuMode {
    Normal,
    #[default]
    Quiet,
    Off,
}

/// The moments Nyu may show up in. The painted Nyu comes with uwu-gpui; until
/// then this is the rule every Nyu appearance has to ask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NyuMoment {
    Saved,
    EmptyWindow,
    LongSearch,
    Tip,
    Greeting,
}

impl NyuMode {
    pub fn allows(self, moment: NyuMoment) -> bool {
        match self {
            Self::Normal => true,
            Self::Quiet => matches!(moment, NyuMoment::Saved | NyuMoment::EmptyWindow | NyuMoment::LongSearch),
            Self::Off => false,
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
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            nyu: NyuMode::default(),
            appearance: Appearance::default(),
            soft_wrap: false,
            line_numbers: true,
            confirm_close: true,
            plugins: Default::default(),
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
    fn quiet_nyu_keeps_to_the_calm_moments() {
        assert!(NyuMode::Quiet.allows(NyuMoment::Saved));
        assert!(!NyuMode::Quiet.allows(NyuMoment::Tip));
        assert!(!NyuMode::Off.allows(NyuMoment::Saved));
        assert!(NyuMode::Normal.allows(NyuMoment::Greeting));
        assert_eq!(Settings::default().nyu, NyuMode::Quiet);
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
