//! The "Plugins" menu: the Notepad++-style tools of the Tauri app, native.
//!
//! A plugin here is what it is in the Tauri app (`docs/plugins.md`): a switch
//! in the settings and a submenu of commands. Everything is compiled in, and
//! nothing runs before it is asked for: the menu is built from constants, a
//! dictionary is read the first time the spell checker is switched on, a
//! window or panel exists once its command was chosen. A start with every
//! plugin on costs what a start without them costs.
//!
//! - [`text`]: the plugins' own helpers without UI (selections, hex, patches, words)
//! - [`edit`]: JSON, XML, Umwandeln and Spalten-Werkzeuge on the active editor
//! - [`compare`]: Vergleichen, a panel under the editor
//! - [`multi_replace`]: Mehrfach-Ersetzen, a window of its own
//! - [`hex`]: Hex-Ansicht, a read-only window
//! - [`spell`]: Rechtschreibung, local German and English dictionaries
//! - [`run`]: Befehl ausführen, a panel with the output

pub mod compare;
pub mod edit;
pub mod hex;
pub mod multi_replace;
pub mod run;
pub mod spell;
pub mod text;

use std::collections::BTreeMap;

use gpui_kit::*;
use serde::{Deserialize, Serialize};
use uwunotes_text::columns::Delimiter;

use crate::menus::OpenSettings;

/// One switch in the settings.
pub struct PluginInfo {
    /// Stable: the key the user's choice is stored under (same ids as the Tauri app).
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub default_enabled: bool,
}

pub const JSON: &str = "json-tools";
pub const XML: &str = "xml-tools";
pub const CONVERTERS: &str = "converters";
pub const COLUMNS: &str = "column-tools";
pub const MULTI_REPLACE: &str = "multi-replace";
pub const COMPARE: &str = "compare-tools";
pub const HEX: &str = "hex-view";
pub const SPELL: &str = "spellcheck";
pub const RUN: &str = "run-command";

pub const PLUGINS: [PluginInfo; 9] = [
    PluginInfo {
        id: JSON,
        name: "JSON-Werkzeuge",
        description: "Formatiert, verdichtet, prüft und maskiert JSON in der Auswahl oder im ganzen Tab.",
        default_enabled: true,
    },
    PluginInfo {
        id: XML,
        name: "XML-Werkzeuge",
        description: "Formatiert, verdichtet und prüft XML.",
        default_enabled: true,
    },
    PluginInfo {
        id: CONVERTERS,
        name: "Umwandeln",
        description: "URL- und HTML-Kodierung hin und zurück.",
        default_enabled: true,
    },
    PluginInfo {
        id: COLUMNS,
        name: uwunotes_text::columns::PLUGIN_NAME,
        description: uwunotes_text::columns::PLUGIN_DESCRIPTION,
        default_enabled: true,
    },
    PluginInfo {
        id: MULTI_REPLACE,
        name: "Mehrfach-Ersetzen",
        description: "Eine Liste von Ersetzungen auf einmal anwenden, in einfacher Schreibweise oder als regulärer Ausdruck.",
        default_enabled: true,
    },
    PluginInfo {
        id: COMPARE,
        name: "Vergleichen",
        description: "Vergleicht den Tab mit der gespeicherten Datei oder dem letzten Git-Stand.",
        default_enabled: true,
    },
    PluginInfo {
        id: HEX,
        name: "Hex-Ansicht",
        description: "Zeigt die Bytes einer Datei als Hex, nur zum Ansehen.",
        default_enabled: true,
    },
    PluginInfo {
        id: SPELL,
        name: "Rechtschreibprüfung",
        description: "Unterstreicht Tippfehler in Text und Markdown, Deutsch oder Englisch. Die Wörterbücher liegen in der App, nichts verlässt das Gerät.",
        default_enabled: false,
    },
    PluginInfo {
        id: RUN,
        name: "Befehl ausführen",
        description: "Führt einen Befehl im Ordner der Datei aus und zeigt die Ausgabe. Läuft lokal mit deinen Rechten.",
        default_enabled: false,
    },
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SpellLanguage {
    #[default]
    De,
    En,
}

impl SpellLanguage {
    pub const ALL: [(Self, &'static str); 2] = [(Self::De, "Deutsch"), (Self::En, "Englisch (USA)")];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunShell {
    #[default]
    Cmd,
    PowerShell,
}

/// What the plugins keep in `settings.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PluginSettings {
    /// Only the switches that differ from the plugin's default, so a later
    /// change of a default reaches everyone who never touched the switch.
    pub overrides: BTreeMap<String, bool>,
    pub spell_language: SpellLanguage,
    /// Words taught with "Zum Wörterbuch hinzufügen".
    pub learned_words: Vec<String>,
    /// Mehrfach-Ersetzen's rows, as the JSON its export writes.
    pub multi_replace: String,
    pub run_command: String,
    pub run_shell: RunShell,
}

impl PluginSettings {
    pub fn enabled(&self, id: &str) -> bool {
        let default = PLUGINS.iter().find(|p| p.id == id).is_some_and(|p| p.default_enabled);
        self.overrides.get(id).copied().unwrap_or(default)
    }

    pub fn set_enabled(&mut self, id: &str, on: bool) {
        let default = PLUGINS.iter().find(|p| p.id == id).is_some_and(|p| p.default_enabled);
        if on == default {
            self.overrides.remove(id);
        } else {
            self.overrides.insert(id.to_owned(), on);
        }
    }
}

actions!(
    uwunotes_plugins,
    [
        JsonFormat,
        JsonMinify,
        JsonSort,
        JsonValidate,
        JsonEscape,
        JsonUnescape,
        XmlFormat,
        XmlMinify,
        XmlValidate,
        UrlEncode,
        UrlDecode,
        HtmlEncode,
        HtmlDecode,
        SortBlockAscending,
        SortBlockDescending,
        SortBlockNumbersAscending,
        SortBlockNumbersDescending,
        InsertSequence,
        SumSelection,
        OpenMultiReplace,
        CompareWithDisk,
        CompareWithGit,
        NextDifference,
        PreviousDifference,
        CloseCompare,
        OpenHexView,
        ToggleSpellInTab,
        OpenRunCommand,
    ]
);

/// Spalten ausrichten (`true`) or Ausrichtung entfernen, on a delimiter;
/// `None` guesses it from the lines.
#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = uwunotes_plugins, no_json)]
pub struct AlignColumns {
    pub align: bool,
    pub delimiter: Option<usize>,
}

#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = uwunotes_plugins, no_json)]
pub struct SetSpellLanguage(pub SpellLanguage);

pub fn delimiter(index: Option<usize>) -> Option<Delimiter> {
    index.and_then(|ix| Delimiter::ALL.get(ix).copied())
}

pub fn bind_keys(cx: &mut App) {
    // F8 as in the Tauri app's compare bar. No `secondary-` (see menus.rs).
    cx.bind_keys([
        KeyBinding::new("f8", NextDifference, None),
        KeyBinding::new("shift-f8", PreviousDifference, None),
    ]);
}

/// The "Plugins" menu: a submenu per switched-on plugin, as in Notepad++.
pub fn menu(settings: &PluginSettings) -> Menu {
    let on = |id| settings.enabled(id);
    let mut items = Vec::new();
    if on(JSON) {
        items.push(MenuItem::submenu(Menu::new("JSON").items([
            MenuItem::action("JSON formatieren", JsonFormat),
            MenuItem::action("JSON formatieren, Schlüssel sortiert", JsonSort),
            MenuItem::action("JSON kompakt (eine Zeile)", JsonMinify),
            MenuItem::action("JSON prüfen", JsonValidate),
            MenuItem::separator(),
            MenuItem::action("Als JSON-String maskieren", JsonEscape),
            MenuItem::action("JSON-String entmaskieren", JsonUnescape),
        ])));
    }
    if on(XML) {
        items.push(MenuItem::submenu(Menu::new("XML").items([
            MenuItem::action("XML formatieren", XmlFormat),
            MenuItem::action("XML kompakt", XmlMinify),
            MenuItem::action("XML prüfen", XmlValidate),
        ])));
    }
    if on(CONVERTERS) {
        items.push(MenuItem::submenu(Menu::new("Umwandeln").items([
            MenuItem::action("URL-kodieren", UrlEncode),
            MenuItem::action("URL-dekodieren", UrlDecode),
            MenuItem::action("HTML-Entities kodieren", HtmlEncode),
            MenuItem::action("HTML-Entities dekodieren", HtmlDecode),
        ])));
    }
    if on(COLUMNS) {
        // Flat on purpose: the kit's menu bar draws no third menu level.
        let delimiters = |align: bool| {
            let verb = if align { "Spalten ausrichten" } else { "Ausrichtung entfernen" };
            let mut list = vec![MenuItem::action(format!("{verb} (Trenner erkennen)"), AlignColumns { align, delimiter: None })];
            list.extend(
                Delimiter::ALL
                    .iter()
                    .enumerate()
                    .map(|(ix, d)| MenuItem::action(format!("{verb}: {}", d.label()), AlignColumns { align, delimiter: Some(ix) })),
            );
            list
        };
        let mut column_items = delimiters(true);
        column_items.push(MenuItem::separator());
        column_items.extend(delimiters(false));
        column_items.extend([
            MenuItem::separator(),
            MenuItem::action("Nach Blockauswahl sortieren (A–Z)", SortBlockAscending),
            MenuItem::action("Nach Blockauswahl sortieren (Z–A)", SortBlockDescending),
            MenuItem::action("Nach Blockauswahl sortieren (Zahlen aufsteigend)", SortBlockNumbersAscending),
            MenuItem::action("Nach Blockauswahl sortieren (Zahlen absteigend)", SortBlockNumbersDescending),
            MenuItem::separator(),
            MenuItem::action("Zahlenreihe einfügen…", InsertSequence),
            MenuItem::action("Markierte Zahlen summieren", SumSelection),
        ]);
        items.push(MenuItem::submenu(Menu::new(uwunotes_text::columns::PLUGIN_NAME).items(column_items)));
    }
    if on(MULTI_REPLACE) {
        items.push(MenuItem::action("Mehrfach-Ersetzen…", OpenMultiReplace));
    }
    if on(COMPARE) {
        items.push(MenuItem::submenu(Menu::new("Vergleichen").items([
            MenuItem::action("Mit gespeicherter Datei vergleichen", CompareWithDisk),
            MenuItem::action("Mit letztem Git-Stand vergleichen", CompareWithGit),
            MenuItem::separator(),
            MenuItem::action("Nächster Unterschied", NextDifference),
            MenuItem::action("Voriger Unterschied", PreviousDifference),
            MenuItem::action("Vergleich schließen", CloseCompare),
        ])));
    }
    if on(HEX) {
        items.push(MenuItem::action("Hex-Ansicht öffnen", OpenHexView));
    }
    if on(SPELL) {
        let mut spell = vec![MenuItem::action("In diesem Tab ein/aus", ToggleSpellInTab), MenuItem::separator()];
        spell.extend(
            SpellLanguage::ALL
                .map(|(lang, label)| MenuItem::action(label, SetSpellLanguage(lang)).checked(settings.spell_language == lang)),
        );
        items.push(MenuItem::submenu(Menu::new("Rechtschreibung").items(spell)));
    }
    if on(RUN) {
        items.push(MenuItem::action("Befehl ausführen…", OpenRunCommand));
    }
    if !items.is_empty() {
        items.push(MenuItem::separator());
    }
    items.push(MenuItem::action("Plugins verwalten…", OpenSettings));
    Menu::new("Plugins").items(items)
}

/// What the plugins hold in the main window. All of it empty until a command
/// is used.
#[derive(Default)]
pub struct PluginState {
    pub compare: Option<compare::ComparePanel>,
    pub run: Option<Entity<run::RunPanel>>,
    pub prompt: Option<edit::PromptBar>,
    pub spell: spell::SpellState,
    pub multi_replace: Option<AnyWindowHandle>,
}

/// Every plugin command, on the main window's root element. A switched-off
/// plugin's commands do nothing even if a shortcut still reaches them.
pub fn register(root: Div, cx: &mut Context<crate::notes::Notes>) -> Div {
    use crate::notes::Notes;
    fn on<A: Action>(
        root: Div,
        id: &'static str,
        handler: fn(&mut Notes, &A, &mut Window, &mut Context<Notes>),
        cx: &mut Context<Notes>,
    ) -> Div {
        root.on_action(cx.listener(move |notes, action: &A, window, cx| {
            if crate::settings::AppSettings::get(cx).plugins.enabled(id) {
                handler(notes, action, window, cx);
            }
        }))
    }
    let root = on(root, JSON, edit::json_format, cx);
    let root = on(root, JSON, edit::json_sort, cx);
    let root = on(root, JSON, edit::json_minify, cx);
    let root = on(root, JSON, edit::json_validate, cx);
    let root = on(root, JSON, edit::json_escape, cx);
    let root = on(root, JSON, edit::json_unescape, cx);
    let root = on(root, XML, edit::xml_format, cx);
    let root = on(root, XML, edit::xml_minify, cx);
    let root = on(root, XML, edit::xml_validate, cx);
    let root = on(root, CONVERTERS, edit::url_encode, cx);
    let root = on(root, CONVERTERS, edit::url_decode, cx);
    let root = on(root, CONVERTERS, edit::html_encode, cx);
    let root = on(root, CONVERTERS, edit::html_decode, cx);
    let root = on(root, COLUMNS, edit::align, cx);
    let root = on(root, COLUMNS, edit::sort_text_ascending, cx);
    let root = on(root, COLUMNS, edit::sort_text_descending, cx);
    let root = on(root, COLUMNS, edit::sort_numbers_ascending, cx);
    let root = on(root, COLUMNS, edit::sort_numbers_descending, cx);
    let root = on(root, COLUMNS, edit::insert_sequence, cx);
    let root = on(root, COLUMNS, edit::sum, cx);
    let root = on(root, MULTI_REPLACE, multi_replace::open, cx);
    let root = on(root, COMPARE, compare::with_disk, cx);
    let root = on(root, COMPARE, compare::with_git, cx);
    let root = on(root, COMPARE, compare::next, cx);
    let root = on(root, COMPARE, compare::previous, cx);
    let root = on(root, COMPARE, compare::close, cx);
    let root = on(root, HEX, hex::open, cx);
    let root = on(root, SPELL, spell::toggle_in_tab, cx);
    let root = on(root, SPELL, spell::set_language, cx);
    on(root, RUN, run::open, cx)
}

/// The panels under the editor, top to bottom.
pub fn panels(state: &PluginState, cx: &mut Context<crate::notes::Notes>) -> Vec<AnyElement> {
    let mut panels = Vec::new();
    if let Some(bar) = &state.prompt {
        panels.push(edit::render_prompt(bar, cx).into_any_element());
    }
    if let Some(panel) = &state.compare {
        panels.push(compare::render(panel, cx).into_any_element());
    }
    if let Some(panel) = &state.run {
        panels.push(panel.clone().into_any_element());
    }
    panels
}

#[cfg(test)]
mod tests {
    use super::{menu, PluginSettings, JSON, RUN, SPELL};
    use gpui_kit::MenuItem;

    #[test]
    fn only_deviations_from_the_default_are_stored() {
        let mut settings = PluginSettings::default();
        assert!(settings.enabled(JSON));
        assert!(!settings.enabled(SPELL));
        assert!(!settings.enabled(RUN));
        settings.set_enabled(SPELL, true);
        settings.set_enabled(JSON, true);
        assert!(settings.enabled(SPELL));
        assert_eq!(settings.overrides.len(), 1);
        settings.set_enabled(SPELL, false);
        assert!(settings.overrides.is_empty());
    }

    #[test]
    fn the_menu_lists_only_switched_on_plugins() {
        let settings = PluginSettings::default();
        let menu = menu(&settings);
        let names: Vec<String> = menu
            .items
            .iter()
            .filter_map(|item| match item {
                MenuItem::Submenu(menu) => Some(menu.name.to_string()),
                MenuItem::Action { name, .. } => Some(name.to_string()),
                _ => None,
            })
            .collect();
        assert!(names.contains(&"JSON".to_owned()));
        assert!(names.contains(&"Hex-Ansicht öffnen".to_owned()));
        assert!(!names.iter().any(|n| n.contains("Befehl") || n.contains("Rechtschreibung")));
        assert_eq!(names.last().unwrap(), "Plugins verwalten…");
    }
}
