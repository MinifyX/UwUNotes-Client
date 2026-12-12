//! Rechtschreibung: German or English, entirely on this device. The
//! dictionaries (igerman98 and SCOWL, the same as the Tauri app's) are part of
//! the program; spellbook reads them in Hunspell's format. Off by default.
//!
//! The editor underlines what the checker reports and offers its guesses in
//! the context menu. Only text and Markdown tabs are checked: in code the
//! words are names, and red names help nobody.
//!
//! Reading a dictionary takes a moment, so it happens on a background thread
//! the first time the plugin is on, never at start-up of a window that does
//! not need it.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::input::{TextDecoration, TextDecorationCollection};
use gpui_kit::component::input::{EditorState, InputEvent, SpellChecker};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use spellbook::Dictionary;

use super::text::{is_compound, words_in};
use super::*;
use crate::notes::Notes;
use crate::settings::AppSettings;

/// Beyond this a tab is not checked: every change checks the whole text.
const MAX_CHECKED_BYTES: usize = 512 * 1024;

fn load(language: SpellLanguage) -> Option<Dictionary> {
    let (aff, dic) = match language {
        SpellLanguage::De => (include_str!("../../assets/dictionaries/de.aff"), include_str!("../../assets/dictionaries/de.dic")),
        SpellLanguage::En => (include_str!("../../assets/dictionaries/en.aff"), include_str!("../../assets/dictionaries/en.dic")),
    };
    Dictionary::new(aff, dic).map_err(|error| eprintln!("uwunotes: dictionary {language:?}: {error}")).ok()
}

#[derive(Default)]
pub struct SpellState {
    dictionaries: HashMap<SpellLanguage, Arc<Dictionary>>,
    loading: HashSet<SpellLanguage>,
    /// Tabs the user switched the check off in.
    off_in: HashSet<String>,
    /// Tabs that have a checker now, in which language, and the watch that
    /// underlines again after every change.
    attached: HashMap<String, Attached>,
}

struct Attached {
    language: SpellLanguage,
    underlines: TextDecorationCollection,
    _watch: Subscription,
}

struct Checker {
    dictionary: Arc<Dictionary>,
    german: bool,
    learned: Rc<RefCell<HashSet<String>>>,
    /// Verdicts per word: a text repeats its words, and a compound check is not free.
    known: RefCell<HashMap<String, bool>>,
}

impl Checker {
    fn correct(&self, word: &str) -> bool {
        let word = word.replace('’', "'");
        if let Some(&verdict) = self.known.borrow().get(&word) {
            return verdict;
        }
        let check = |w: &str| self.dictionary.check(w);
        let verdict = check(&word) || self.learned.borrow().contains(&word) || (self.german && is_compound(&word, &check));
        let mut known = self.known.borrow_mut();
        if known.len() > 50_000 {
            known.clear();
        }
        known.insert(word, verdict);
        verdict
    }
}

impl SpellChecker for Checker {
    fn misspelled_words(&self, text: &str, _: &App) -> Vec<Range<usize>> {
        if text.len() > MAX_CHECKED_BYTES {
            return Vec::new();
        }
        words_in(text).into_iter().filter(|range| !self.correct(&text[range.clone()])).collect()
    }

    fn guesses(&self, word: &str, _: &App) -> Vec<SharedString> {
        let mut out = Vec::new();
        self.dictionary.suggest(word, &mut out);
        // The German dictionary also knows compound halves like `-set`; nobody means those.
        out.into_iter().filter(|w| !w.starts_with('-') && !w.ends_with('-')).take(8).map(Into::into).collect()
    }

    fn learn(&self, word: &str, cx: &mut App) {
        let word = word.replace('’', "'");
        self.learned.borrow_mut().insert(word.clone());
        self.known.borrow_mut().remove(&word);
        AppSettings::update(cx, |s| {
            if !s.plugins.learned_words.contains(&word) {
                s.plugins.learned_words.push(word);
            }
        });
    }
}

fn is_prose(path: Option<&std::path::Path>) -> bool {
    match path.and_then(|p| p.extension()).map(|e| e.to_string_lossy().to_lowercase()) {
        None => true,
        Some(ext) => matches!(ext.as_str(), "txt" | "text" | "md" | "markdown" | "mdown" | "log"),
    }
}

/// Gives every live editor the checker it should have now: after a switch,
/// a language change, a new tab. Costs nothing while the plugin is off.
pub fn apply(notes: &mut Notes, cx: &mut Context<Notes>) {
    let settings = AppSettings::get(cx).plugins.clone();
    let enabled = settings.enabled(SPELL);
    if !enabled && notes.plugins.spell.attached.is_empty() {
        return;
    }
    let language = settings.spell_language;
    let dictionary = notes.plugins.spell.dictionaries.get(&language).cloned();
    if enabled && dictionary.is_none() {
        start_loading(language, cx, &mut notes.plugins.spell);
    }
    let learned = Rc::new(RefCell::new(settings.learned_words.iter().cloned().collect::<HashSet<_>>()));
    for (id, editor, path) in notes.live_editors(cx) {
        let wanted = enabled && is_prose(path.as_deref()) && !notes.plugins.spell.off_in.contains(&id);
        let state = &mut notes.plugins.spell;
        match (&dictionary, wanted) {
            (Some(dictionary), true) => {
                if state.attached.get(&id).map(|a| a.language) == Some(language) {
                    continue;
                }
                let checker = Rc::new(Checker {
                    dictionary: dictionary.clone(),
                    german: language == SpellLanguage::De,
                    learned: learned.clone(),
                    known: RefCell::default(),
                });
                if let Some(old) = state.attached.remove(&id) {
                    old.underlines.clear(cx);
                }
                let underlines = editor.update(cx, |editor, cx| {
                    editor.set_spell_checker(Some(checker.clone()), cx);
                    editor.create_decorations_collection(Vec::new(), cx)
                });
                underline(&editor, &checker, &underlines, cx);
                let watch = cx.subscribe(&editor, {
                    let underlines = underlines.clone();
                    move |_, editor, event: &InputEvent, cx| {
                        if matches!(event, InputEvent::Change) {
                            underline(&editor, &checker, &underlines, cx);
                        }
                    }
                });
                state.attached.insert(id, Attached { language, underlines, _watch: watch });
            }
            _ => {
                if let Some(old) = state.attached.remove(&id) {
                    editor.update(cx, |editor, cx| editor.set_spell_checker(None, cx));
                    old.underlines.clear(cx);
                }
            }
        }
    }
}

/// The kit underlines the checker's findings only in a plain input, not in
/// the code editor every tab uses. So they go into a decoration collection of
/// the editor's own, drawn as the same red wavy line. Guesses and "learn"
/// still come from the checker through the context menu.
fn underline(editor: &Entity<EditorState>, checker: &Checker, underlines: &TextDecorationCollection, cx: &mut App) {
    let text = editor.read(cx).value().to_string();
    let words = checker.misspelled_words(&text, cx);
    let style = HighlightStyle {
        underline: Some(UnderlineStyle { color: Some(cx.theme().danger), thickness: px(1.), wavy: true }),
        ..Default::default()
    };
    underlines.set(words.into_iter().map(|range| TextDecoration::new(range, style)).collect(), cx);
}
fn start_loading(language: SpellLanguage, cx: &mut Context<Notes>, state: &mut SpellState) {
    if !state.loading.insert(language) {
        return;
    }
    let task = cx.background_spawn(async move { load(language) });
    cx.spawn(async move |this, cx| {
        let dictionary = task.await;
        this.update(cx, |notes, cx| {
            notes.plugins.spell.loading.remove(&language);
            match dictionary {
                Some(dictionary) => {
                    notes.plugins.spell.dictionaries.insert(language, Arc::new(dictionary));
                    apply(notes, cx);
                }
                None => notes.set_status("Das Wörterbuch konnte nicht geladen werden.", cx),
            }
        })
        .ok();
    })
    .detach();
}

pub fn toggle_in_tab(notes: &mut Notes, _: &ToggleSpellInTab, _: &mut Window, cx: &mut Context<Notes>) {
    let Some(id) = notes.active_doc_id() else { return };
    let off = &mut notes.plugins.spell.off_in;
    let now_off = if off.remove(&id) { false } else { off.insert(id) };
    apply(notes, cx);
    notes.set_status(if now_off { "Rechtschreibprüfung in diesem Tab aus." } else { "Rechtschreibprüfung in diesem Tab an." }, cx);
}

pub fn set_language(_: &mut Notes, action: &SetSpellLanguage, _: &mut Window, cx: &mut Context<Notes>) {
    let language = action.0;
    // The settings observer re-applies.
    AppSettings::update(cx, |s| s.plugins.spell_language = language);
}

#[cfg(test)]
mod tests {
    use super::{is_prose, load, Arc, Checker, RefCell, Rc, SpellLanguage};

    #[test]
    fn the_bundled_dictionaries_know_their_words() {
        let de = load(SpellLanguage::De).expect("German dictionary parses");
        assert!(de.check("Haus"));
        assert!(de.check("Straße"));
        assert!(!de.check("Hauss"));
        let checker = Checker { dictionary: Arc::new(de), german: true, learned: Rc::default(), known: RefCell::default() };
        assert!(checker.correct("Rechtschreibprüfung"));
        let en = load(SpellLanguage::En).expect("English dictionary parses");
        assert!(en.check("house"));
        assert!(!en.check("hoouse"));
        let mut out = Vec::new();
        en.suggest("hoouse", &mut out);
        assert!(out.iter().any(|w| w == "house"));
    }

    #[test]
    fn code_is_not_checked() {
        assert!(is_prose(None));
        assert!(is_prose(Some(std::path::Path::new("a/notiz.md"))));
        assert!(!is_prose(Some(std::path::Path::new("main.rs"))));
    }
}
