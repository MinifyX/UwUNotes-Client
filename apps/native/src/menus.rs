//! The classic menu bar and its keyboard shortcuts.
//!
//! The menu is the main way into every function (Mini looks for things in the
//! menu, not in a command palette), so every module that adds a function also
//! adds its entry here. Shortcuts follow Notepad++ where it has one.

use gpui_kit::component::input::{Copy, Cut, Delete, Paste, Redo, SelectAll, Undo};
use gpui_kit::*;
use uwunotes_editor::view::{
    FoldAll, FoldLevel1, FoldLevel2, FoldLevel3, FoldLevel4, SelectAllOccurrences, SelectNextOccurrence,
    UnfoldAll,
};

use crate::settings::{Appearance, NyuMode, Settings};

actions!(
    uwunotes,
    [
        NewNote,
        Open,
        OpenRemote,
        Save,
        SaveAs,
        SaveAll,
        Reload,
        CloseTab,
        CloseAll,
        CloseOthers,
        ReopenClosed,
        ClearRecent,
        Quit,
        NextTab,
        PreviousTab,
        ToggleSoftWrap,
        ToggleLineNumbers,
        OpenSettings,
        About,
        // Search (search_ui.rs)
        Find,
        FindReplace,
        FindInFilesOpen,
        FindInFiles,
        FindNext,
        FindPrevious,
        FindAllInCurrent,
        FindAllInOpen,
        SelectAllMatches,
        ReplaceNext,
        ReplaceAll,
        ReplaceAllOpen,
        StopSearch,
        ToggleResults,
        NextResult,
        PreviousResult,
        CloseFind,
        CheckUpdates,
        InstallUpdate,
        ZoomIn,
        ZoomOut,
        ZoomReset,
    ]
);

/// "Recent files" entry number N.
#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = uwunotes, no_json)]
pub struct OpenRecent(pub usize);

#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = uwunotes, no_json)]
pub struct SetAppearance(pub Appearance);

#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = uwunotes, no_json)]
pub struct SetNyu(pub NyuMode);

/// Ansicht › Oberflächengröße, in percent.
#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = uwunotes, no_json)]
pub struct SetUiScale(pub u32);

pub fn bind_keys(cx: &mut App) {
    // `secondary-` needs the OS passed in, which `KeyBinding::new` does not do,
    // and the keystrokes must be `&'static str`: hence a macro, not format!.
    macro_rules! m {
        ($keys:literal) => {
            if cfg!(target_os = "macos") { concat!("cmd-", $keys) } else { concat!("ctrl-", $keys) }
        };
    }
    cx.bind_keys([
        KeyBinding::new(m!("n"), NewNote, None),
        KeyBinding::new(m!("o"), Open, None),
        KeyBinding::new(m!("alt-o"), OpenRemote, None),
        KeyBinding::new(m!("s"), Save, None),
        KeyBinding::new(m!("alt-s"), SaveAs, None),
        KeyBinding::new(m!("shift-s"), SaveAll, None),
        KeyBinding::new(m!("w"), CloseTab, None),
        KeyBinding::new(m!("shift-w"), CloseAll, None),
        KeyBinding::new(m!("shift-t"), ReopenClosed, None),
        KeyBinding::new(m!("q"), Quit, None),
        KeyBinding::new("ctrl-tab", NextTab, None),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, None),
        KeyBinding::new("alt-z", ToggleSoftWrap, None),
        KeyBinding::new(m!(","), OpenSettings, None),
        KeyBinding::new("f1", About, None),
        // Zoom: the editor's text only, as in the Tauri version (and Notepad++).
        KeyBinding::new(m!("="), ZoomIn, None),
        KeyBinding::new(m!("+"), ZoomIn, None),
        KeyBinding::new(m!("shift-="), ZoomIn, None),
        KeyBinding::new(m!("-"), ZoomOut, None),
        KeyBinding::new(m!("0"), ZoomReset, None),
        // Search: Notepad++'s keys where it has them.
        KeyBinding::new(m!("f"), Find, None),
        KeyBinding::new(m!("h"), FindReplace, None),
        KeyBinding::new(m!("shift-f"), FindInFilesOpen, None),
        KeyBinding::new("f3", FindNext, None),
        KeyBinding::new("shift-f3", FindPrevious, None),
        KeyBinding::new("alt-enter", SelectAllMatches, None),
        KeyBinding::new("f4", NextResult, None),
        KeyBinding::new("shift-f4", PreviousResult, None),
        KeyBinding::new("f7", ToggleResults, None),
        KeyBinding::new("escape", CloseFind, Some("FindBar")),
    ]);
}

pub fn build(settings: &Settings, recent: &[String]) -> Vec<Menu> {
    let mut recent_items: Vec<MenuItem> = recent
        .iter()
        .enumerate()
        .map(|(ix, path)| MenuItem::action(format!("{} {path}", ix + 1), OpenRecent(ix)))
        .collect();
    if recent_items.is_empty() {
        recent_items.push(MenuItem::action("Noch keine", ClearRecent).disabled(true));
    } else {
        recent_items.extend([MenuItem::separator(), MenuItem::action("Liste leeren", ClearRecent)]);
    }

    let mut file = vec![
        MenuItem::action("Neu", NewNote),
        MenuItem::action("Öffnen…", Open),
        MenuItem::action("Von Server öffnen…", OpenRemote),
        MenuItem::submenu(Menu::new("Zuletzt geöffnet").items(recent_items)),
        MenuItem::action("Neu laden", Reload),
        MenuItem::separator(),
        MenuItem::action("Speichern", Save),
        MenuItem::action("Speichern unter…", SaveAs),
        MenuItem::action("Alle speichern", SaveAll),
        MenuItem::separator(),
        MenuItem::action("Schließen", CloseTab),
        MenuItem::action("Alle schließen", CloseAll),
        MenuItem::action("Alle anderen schließen", CloseOthers),
        MenuItem::action("Geschlossenen Tab wiederherstellen", ReopenClosed),
    ];
    // On macOS "Quit" and "Settings" live in the app menu.
    if !cfg!(target_os = "macos") {
        file.extend([MenuItem::separator(), MenuItem::action("Beenden", Quit)]);
    }

    let appearance = Appearance::ALL
        .map(|(value, label)| MenuItem::action(label, SetAppearance(value)).checked(settings.appearance == value));
    let nyu = NyuMode::ALL.map(|(value, label)| MenuItem::action(label, SetNyu(value)).checked(settings.nyu == value));

    let mut menus = Vec::new();
    if cfg!(target_os = "macos") {
        menus.push(Menu::new("UwUNotes").items([
            MenuItem::action("Über UwUNotes", About),
            MenuItem::separator(),
            MenuItem::action("Einstellungen…", OpenSettings),
            MenuItem::separator(),
            MenuItem::action("UwUNotes beenden", Quit),
        ]));
    }
    menus.extend([
        Menu::new("Datei").items(file),
        Menu::new("Bearbeiten").items([
            MenuItem::action("Rückgängig", Undo),
            MenuItem::action("Wiederholen", Redo),
            MenuItem::separator(),
            MenuItem::action("Ausschneiden", Cut),
            MenuItem::action("Kopieren", Copy),
            MenuItem::action("Einfügen", Paste),
            MenuItem::action("Löschen", Delete),
            MenuItem::separator(),
            MenuItem::action("Alles markieren", SelectAll),
            MenuItem::action("Nächstes Vorkommen auswählen", SelectNextOccurrence),
            MenuItem::action("Alle Vorkommen auswählen", SelectAllOccurrences),
        ]),
        Menu::new("Suchen").items([
            MenuItem::action("Suchen…", Find),
            MenuItem::action("Ersetzen…", FindReplace),
            MenuItem::action("In Dateien suchen…", FindInFilesOpen),
            MenuItem::separator(),
            MenuItem::action("Weitersuchen", FindNext),
            MenuItem::action("Rückwärts suchen", FindPrevious),
            MenuItem::action("Alle Treffer markieren", SelectAllMatches),
            MenuItem::separator(),
            MenuItem::action("Alle finden in aktueller Datei", FindAllInCurrent),
            MenuItem::action("Alle finden in allen geöffneten Dateien", FindAllInOpen),
            MenuItem::action("In allen geöffneten Dateien ersetzen", ReplaceAllOpen),
            MenuItem::separator(),
            MenuItem::action("Suchergebnisse ein/aus", ToggleResults),
            MenuItem::action("Nächstes Suchergebnis", NextResult),
            MenuItem::action("Vorheriges Suchergebnis", PreviousResult),
        ]),
        Menu::new("Ansicht").items([
            MenuItem::action("Zeilenumbruch", ToggleSoftWrap).checked(settings.soft_wrap),
            MenuItem::action("Zeilennummern", ToggleLineNumbers).checked(settings.line_numbers),
            MenuItem::separator(),
            MenuItem::action("Vergrößern", ZoomIn),
            MenuItem::action("Verkleinern", ZoomOut),
            MenuItem::action("Originalgröße", ZoomReset),
            MenuItem::submenu(Menu::new("Oberflächengröße").items(crate::settings::UI_SCALES.map(|scale| {
                MenuItem::action(format!("{scale} %"), SetUiScale(scale)).checked(settings.ui_scale == scale)
            }))),
            MenuItem::separator(),
            MenuItem::submenu(Menu::new("Falten").items([
                MenuItem::action("Alles zuklappen", FoldAll),
                MenuItem::action("Alles aufklappen", UnfoldAll),
                MenuItem::separator(),
                MenuItem::action("Ebene 1 zuklappen", FoldLevel1),
                MenuItem::action("Ebene 2 zuklappen", FoldLevel2),
                MenuItem::action("Ebene 3 zuklappen", FoldLevel3),
                MenuItem::action("Ebene 4 zuklappen", FoldLevel4),
            ])),
            MenuItem::separator(),
            MenuItem::submenu(Menu::new("Design").items(appearance)),
            MenuItem::submenu(Menu::new("Nyu").items(nyu)),
            MenuItem::separator(),
            MenuItem::action("Nächster Tab", NextTab),
            MenuItem::action("Vorheriger Tab", PreviousTab),
        ]),
    ]);
    if !cfg!(target_os = "macos") {
        menus.push(Menu::new("Einstellungen").items([MenuItem::action("Einstellungen…", OpenSettings)]));
    }
    menus.extend([
        crate::plugins::menu(&settings.plugins),
        Menu::new("Hilfe").items([
            MenuItem::action("Nach Updates suchen…", CheckUpdates),
            MenuItem::action("Update installieren", InstallUpdate),
            MenuItem::separator(),
            MenuItem::action("Über UwUNotes", About),
        ]),
    ]);
    menus
}
