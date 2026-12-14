//! Search in the window: the find bar above the editor, and the result list
//! below it, as in Notepad++.
//!
//! One bar for everything: "Suchen" (Strg+F), "Ersetzen" (Strg+H) and "In
//! Dateien suchen" (Strg+Umschalt+F) are the same bar with more or fewer rows.
//! "Einfach" is the first tab and the default: plain text, blocks as chips
//! (`{Zahl}`), and in the replacement `{1}`, `{1+10}` and `{Nr}`. "Regex" is
//! the second tab. Every match of the active tab is marked while the bar is
//! open, and "Alle finden" fills the list, which stays until the next search.
//!
//! The matching itself is `find`; this module only wires it to the window.

use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{
    Escape, InlineToken, Input, InputContent, InputEvent, InputState, OverviewRulerDecoration, OverviewRulerDecorationCollection,
    OverviewRulerLane, RangeDecoration, RangeDecorationCollection, RangeDecorationStyle,
};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, IconName, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use uwunotes_search::{SearchEvent, Searches};
use uwunotes_text::simple_pattern::{self, block_spec, Piece, ReplacePiece, BLOCKS};

use crate::find::{self, Hit, Query};
use crate::menus::*;
use crate::notes::{Body, Notes};

/// Which rows the bar shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BarMode {
    Find,
    Replace,
    Files,
}

/// Where a result group lives: an open tab or a file on disk.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Doc(String),
    File(PathBuf),
}

pub struct Group {
    pub target: Target,
    pub label: String,
    pub hits: Vec<Hit>,
}

#[derive(Clone, Copy)]
enum Row {
    Header(usize),
    Hit(usize, usize),
}

/// The result list: one search, grouped by file, Notepad++'s "Suchergebnisse".
pub struct Results {
    pub title: String,
    pub query: Query,
    pub groups: Vec<Group>,
    collapsed: HashSet<usize>,
    rows: Vec<Row>,
    /// The row last jumped to, for F4 / Umschalt+F4.
    selected: Option<usize>,
    pub running: bool,
    pub summary: String,
}

impl Results {
    fn new(title: String, query: Query) -> Self {
        Self { title, query, groups: Vec::new(), collapsed: HashSet::new(), rows: Vec::new(), selected: None, running: false, summary: String::new() }
    }

    fn rebuild_rows(&mut self) {
        self.rows.clear();
        for (g, group) in self.groups.iter().enumerate() {
            self.rows.push(Row::Header(g));
            if !self.collapsed.contains(&g) {
                self.rows.extend((0..group.hits.len()).map(|h| Row::Hit(g, h)));
            }
        }
    }

    fn total(&self) -> usize {
        self.groups.iter().map(|g| g.hits.len()).sum()
    }

    fn count_line(&self) -> String {
        let (hits, files) = (self.total(), self.groups.len());
        let files = if files == 1 { "1 Datei".to_owned() } else { format!("{files} Dateien") };
        format!("{hits} Treffer in {files}")
    }
}

/// The marks of the active search in one editor: a fill behind every match,
/// and a tick on the scrollbar.
pub struct Marks {
    ranges: RangeDecorationCollection,
    ruler: OverviewRulerDecorationCollection,
}

pub struct FindState {
    pub open: bool,
    pub mode: BarMode,
    pub query_input: Entity<InputState>,
    pub replace_input: Entity<InputState>,
    pub folder_input: Entity<InputState>,
    pub include_input: Entity<InputState>,
    pub exclude_input: Entity<InputState>,
    pub regex: bool,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub preserve_case: bool,
    /// "3 von 12", or what is wrong with the pattern.
    pub info: SharedString,
    pub error: bool,
    /// Match ranges of the active tab for the current query.
    matches: Vec<Range<usize>>,
    /// Where the caret was when the query started changing: typing searches
    /// from there, not from the last match.
    anchor: Option<usize>,
    pub results: Option<Results>,
    pub results_open: bool,
    list_scroll: UniformListScrollHandle,
    searches: Arc<Searches>,
    run: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl FindState {
    pub fn new(window: &mut Window, cx: &mut Context<Notes>) -> Self {
        let query_input = cx.new(|cx| InputState::new(window, cx).placeholder("Suchen – {Zahl}, {Wort} … über „Bausteine“"));
        let replace_input = cx.new(|cx| InputState::new(window, cx).placeholder("Ersetzen durch – {1}, {1+10}, {Nr}"));
        let folder_input = cx.new(|cx| InputState::new(window, cx).placeholder("Ordner"));
        let include_input = cx.new(|cx| InputState::new(window, cx).placeholder("Nur Dateien, z. B. *.txt, *.cfg"));
        let exclude_input = cx.new(|cx| InputState::new(window, cx).placeholder("Ohne, z. B. *.log"));
        let subscriptions = vec![
            cx.subscribe_in(&query_input, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => this.query_changed(window, cx),
                InputEvent::PressEnter { shift, .. } => {
                    if this.find.mode == BarMode::Files {
                        this.find_in_files(&FindInFiles, window, cx);
                    } else {
                        this.step(*shift, window, cx);
                    }
                }
                _ => {}
            }),
            cx.subscribe_in(&replace_input, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => this.replacement_changed(window, cx),
                InputEvent::PressEnter { .. } => this.replace_next(&ReplaceNext, window, cx),
                _ => {}
            }),
            cx.subscribe_in(&folder_input, window, |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.find_in_files(&FindInFiles, window, cx);
                }
            }),
        ];
        Self {
            open: false,
            mode: BarMode::Find,
            query_input,
            replace_input,
            folder_input,
            include_input,
            exclude_input,
            regex: false,
            case_sensitive: false,
            whole_word: false,
            preserve_case: false,
            info: SharedString::default(),
            error: false,
            matches: Vec::new(),
            anchor: None,
            results: None,
            results_open: false,
            list_scroll: UniformListScrollHandle::new(),
            searches: Arc::new(Searches::default()),
            run: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn query(&self, cx: &App) -> Query {
        Query {
            text: self.query_input.read(cx).value().to_string(),
            regex: self.regex,
            case_sensitive: self.case_sensitive,
            whole_word: self.whole_word,
        }
    }

    fn replacement(&self, cx: &App) -> String {
        self.replace_input.read(cx).value().to_string()
    }
}

/// The blocks of an Einfach query as chips; the text stays `{Zahl}`, so the
/// history and copy and paste keep working with plain text.
fn query_chips(text: &str) -> InputContent {
    let mut content = InputContent::new(text.to_owned());
    for piece in simple_pattern::parse_simple(text) {
        let Piece::Block(block) = piece else { continue };
        let spec = block_spec(block.block);
        let mut label = spec.label.to_owned();
        if !block.arg.is_empty() {
            label = format!("{label}: {}", block.arg);
        }
        if block.optional {
            label.push('?');
        }
        if block.group > 0 {
            label = format!("{label} ({})", block.group);
        }
        let token = InlineToken::new(format!("b{}", block.span.start), text[block.span.clone()].to_owned()).with_label(label);
        if let Ok(next) = content.clone().with_token(block.span.clone(), token) {
            content = next;
        }
    }
    content
}

/// `{1}`, `{1+10}` and `{Nr}` in the replacement as chips.
fn replacement_chips(text: &str, groups: usize) -> InputContent {
    let mut content = InputContent::new(text.to_owned());
    for piece in simple_pattern::parse_replacement(text, groups) {
        let (span, label) = match piece {
            ReplacePiece::Ref { group, add, span } => {
                let label = match add {
                    0 => format!("{group}"),
                    add if add > 0 => format!("{group} + {add}"),
                    add => format!("{group} − {}", -add),
                };
                (span, if group == 0 { label.replacen('0', "Treffer", 1) } else { label })
            }
            ReplacePiece::Counter { start, span } => (span, if start == 1 { "Nr".to_owned() } else { format!("Nr ab {start}") }),
            ReplacePiece::Text { span, .. } if text[span.clone()].starts_with('{') => (span.clone(), text[span].trim_matches(['{', '}']).to_owned()),
            ReplacePiece::Text { .. } => continue,
        };
        let token = InlineToken::new(format!("r{}", span.start), text[span.clone()].to_owned()).with_label(label);
        if let Ok(next) = content.clone().with_token(span, token) {
            content = next;
        }
    }
    content
}

fn display_relative(path: &Path, root: &Path) -> String {
    path.strip_prefix(root).unwrap_or(path).display().to_string()
}

impl Notes {
    // ---- opening and closing the bar -------------------------------------

    fn open_bar(&mut self, mode: BarMode, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self.active_editor(cx).map(|editor| editor.read(cx).selected_text().to_string()).unwrap_or_default();
        self.find.open = true;
        self.find.mode = mode;
        // A selection on one line is what the user wants to find; Notepad++
        // does the same. A selection over lines is a range, not a query.
        if !selected.is_empty() && !selected.contains('\n') {
            let text = if self.find.regex { regex_escape(&selected) } else { selected };
            self.find.query_input.update(cx, |input, cx| input.set_value(text, window, cx));
        }
        if mode == BarMode::Files && self.find.folder_input.read(cx).value().is_empty() {
            if let Some(folder) = self.active_folder() {
                self.find.folder_input.update(cx, |input, cx| input.set_value(folder.display().to_string(), window, cx));
            }
        }
        self.find.anchor = self.active_editor(cx).map(|editor| editor.read(cx).selected_range().start);
        self.find.query_input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self.refresh_chips(cx);
        self.refresh_matches(cx);
        cx.notify();
    }

    pub fn find(&mut self, _: &Find, window: &mut Window, cx: &mut Context<Self>) {
        self.open_bar(BarMode::Find, window, cx);
    }

    pub fn find_replace(&mut self, _: &FindReplace, window: &mut Window, cx: &mut Context<Self>) {
        self.open_bar(BarMode::Replace, window, cx);
    }

    pub fn find_in_files_open(&mut self, _: &FindInFilesOpen, window: &mut Window, cx: &mut Context<Self>) {
        self.open_bar(BarMode::Files, window, cx);
    }

    /// The editor's own Strg+F / Strg+H, which it hands on because it is not
    /// `searchable`: the same bar.
    pub fn editor_search(&mut self, _: &gpui_kit::component::input::Search, window: &mut Window, cx: &mut Context<Self>) {
        self.open_bar(BarMode::Find, window, cx);
    }

    pub fn editor_replace(&mut self, _: &gpui_kit::component::input::Replace, window: &mut Window, cx: &mut Context<Self>) {
        self.open_bar(BarMode::Replace, window, cx);
    }

    pub fn close_find(&mut self, _: &CloseFind, window: &mut Window, cx: &mut Context<Self>) {
        self.find.open = false;
        self.clear_marks(cx);
        if let Some(editor) = self.active_editor(cx) {
            editor.update(cx, |editor, cx| editor.focus(window, cx));
        }
        cx.notify();
    }

    fn escape_in_bar(&mut self, _: &Escape, window: &mut Window, cx: &mut Context<Self>) {
        self.close_find(&CloseFind, window, cx);
    }

    // ---- the query --------------------------------------------------------

    fn query_changed(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.refresh_chips(cx);
        self.refresh_matches(cx);
        // Typing searches as it goes, from where the caret was.
        if self.find.mode != BarMode::Files {
            if let Some(anchor) = self.find.anchor {
                if let Some(ix) = find::next_match(&self.find.matches, &(anchor..anchor), false) {
                    self.select_match(ix, cx);
                }
            }
        }
        cx.notify();
    }

    fn replacement_changed(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.refresh_chips(cx);
        cx.notify();
    }

    fn refresh_chips(&mut self, cx: &mut Context<Self>) {
        let query = self.find.query(cx);
        let query_content = if query.regex { InputContent::new(query.text.clone()) } else { query_chips(&query.text) };
        self.find.query_input.update(cx, |input, cx| {
            input.set_tokens(query_content, cx).ok();
        });
        let replacement = self.find.replacement(cx);
        let groups = if query.regex { 0 } else { simple_pattern::compile_simple(&query.text).ok().flatten().map_or(0, |c| c.groups) };
        let replace_content = if query.regex { InputContent::new(replacement.clone()) } else { replacement_chips(&replacement, groups) };
        self.find.replace_input.update(cx, |input, cx| {
            input.set_tokens(replace_content, cx).ok();
        });
    }

    /// Recounts the matches in the active tab and marks them.
    pub fn refresh_matches(&mut self, cx: &mut Context<Self>) {
        if !self.find.open {
            return;
        }
        let query = self.find.query(cx);
        let text = self.docs.get(self.active).map(|d| d.text(cx)).unwrap_or_default();
        self.find.error = false;
        self.find.matches = match query.compile() {
            Ok(Some(search)) => find::find_all(&text, &search),
            Ok(None) => Vec::new(),
            Err(problem) => {
                self.find.error = true;
                self.find.info = problem.into();
                self.clear_marks(cx);
                return;
            }
        };
        self.update_info(cx);
        self.paint_marks(cx);
    }

    fn update_info(&mut self, cx: &mut Context<Self>) {
        let total = self.find.matches.len();
        let selection = self.active_editor(cx).map(|e| e.read(cx).selected_range());
        let current = selection.and_then(|s| self.find.matches.iter().position(|m| *m == s));
        self.find.info = match (total, current) {
            (0, _) if self.find.query_input.read(cx).value().is_empty() => "".into(),
            (0, _) => "Keine Treffer".into(),
            (total, Some(ix)) => format!("{} von {total}", ix + 1).into(),
            (1, None) => "1 Treffer".into(),
            (total, None) => format!("{total} Treffer").into(),
        };
    }

    fn paint_marks(&mut self, cx: &mut Context<Self>) {
        let (fill, tick) = {
            let theme = cx.theme();
            (theme.warning.opacity(0.35), theme.warning)
        };
        let Some(doc) = self.docs.get_mut(self.active) else { return };
        let Body::Live(pane, _) = &doc.body else { return };
        let editor = pane.read(cx).state.clone();
        let ranges: Vec<RangeDecoration> = self
            .find
            .matches
            .iter()
            .filter(|m| !m.is_empty())
            .map(|m| RangeDecoration::new(m.clone()).with_style(RangeDecorationStyle::Fill).with_color(fill))
            .collect();
        let ticks: Vec<OverviewRulerDecoration> = self
            .find
            .matches
            .iter()
            .map(|m| OverviewRulerDecoration::new(m.clone()).with_lane(OverviewRulerLane::Center).with_color(tick))
            .collect();
        match &doc.marks {
            Some(marks) => {
                marks.ranges.set(ranges, cx);
                marks.ruler.set(ticks, cx);
            }
            None => {
                let marks = editor.update(cx, |editor, cx| Marks {
                    ranges: editor.create_range_decorations_collection(ranges, cx),
                    ruler: editor.create_overview_ruler_decorations_collection(ticks, cx),
                });
                doc.marks = Some(marks);
            }
        }
    }

    /// Takes the marks out of every tab; they belong to an open bar.
    pub fn clear_marks(&mut self, cx: &mut Context<Self>) {
        for doc in &self.docs {
            if let Some(marks) = &doc.marks {
                marks.ranges.clear(cx);
                marks.ruler.clear(cx);
            }
        }
    }

    fn select_match(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(range) = self.find.matches.get(ix).cloned() else { return };
        if let Some(editor) = self.active_editor(cx) {
            editor.update(cx, |editor, cx| editor.set_selected_range(range, cx));
        }
        self.update_info(cx);
    }

    /// F3 and Umschalt+F3, Enter and Umschalt+Enter in the field.
    fn step(&mut self, backwards: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.find.open {
            self.open_bar(BarMode::Find, window, cx);
        }
        self.refresh_matches(cx);
        let Some(selection) = self.active_editor(cx).map(|e| e.read(cx).selected_range()) else { return };
        match find::next_match(&self.find.matches, &selection, backwards) {
            Some(ix) => {
                let wrapped = if backwards { self.find.matches[ix].start >= selection.start } else { self.find.matches[ix].start < selection.start };
                self.select_match(ix, cx);
                self.find.anchor = Some(self.find.matches[ix].start);
                if wrapped {
                    self.find.info = format!("{} · wieder am {}", self.find.info, if backwards { "Ende" } else { "Anfang" }).into();
                }
            }
            None if !self.find.error => self.find.info = "Keine Treffer".into(),
            None => {}
        }
        cx.notify();
    }

    pub fn find_next(&mut self, _: &FindNext, window: &mut Window, cx: &mut Context<Self>) {
        self.step(false, window, cx);
    }

    pub fn find_previous(&mut self, _: &FindPrevious, window: &mut Window, cx: &mut Context<Self>) {
        self.step(true, window, cx);
    }

    /// Every match selected at once, one cursor each: type to change them all.
    pub fn select_all_matches(&mut self, _: &SelectAllMatches, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_matches(cx);
        if self.find.matches.is_empty() {
            return;
        }
        let selections = self.find.matches.iter().map(|m| (m.clone(), false)).collect();
        if let Some(editor) = self.active_editor(cx) {
            editor.update(cx, |editor, cx| {
                editor.set_selections(selections, cx);
                editor.focus(window, cx);
            });
        }
        self.find.info = format!("{} Treffer markiert", self.find.matches.len()).into();
        cx.notify();
    }

    // ---- replacing ----------------------------------------------------------

    pub fn replace_next(&mut self, _: &ReplaceNext, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.find.query(cx);
        let Ok(Some(search)) = query.compile() else { return };
        let Some(editor) = self.active_editor(cx) else { return };
        let (text, selection) = editor.read_with(cx, |e, _| (e.value().to_string(), e.selected_range()));
        self.refresh_matches(cx);
        // The selection is a match: replace it, then go on. Otherwise only go
        // to the next one, so nothing is replaced unseen.
        if let Some(ix) = self.find.matches.iter().position(|m| *m == selection) {
            let template = self.find.replacement(cx);
            if let Some(with) = find::replacement_for(&text, &search, &selection, &template, ix, self.find.preserve_case) {
                editor.update(cx, |editor, cx| editor.replace(with, window, cx));
                self.refresh_matches(cx);
            }
        }
        self.step(false, window, cx);
    }

    pub fn replace_all(&mut self, _: &ReplaceAll, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.find.query(cx);
        let search = match query.compile() {
            Ok(Some(search)) => search,
            Ok(None) => return,
            Err(problem) => {
                self.find.info = problem.into();
                self.find.error = true;
                return cx.notify();
            }
        };
        let template = self.find.replacement(cx);
        let preserve_case = self.find.preserve_case;
        let Some(editor) = self.active_editor(cx) else { return };
        let text = editor.read(cx).value().to_string();
        let (new_text, count) = find::replace_all(&text, &search, &template, preserve_case);
        if count > 0 && new_text != text {
            // One step to undo, like every other editor.
            editor.update(cx, |editor, cx| editor.replace_all(new_text, window, cx));
        }
        self.refresh_matches(cx);
        self.find.info = match count {
            0 => "Nichts ersetzt".into(),
            1 => "1 Treffer ersetzt".into(),
            n => format!("{n} Treffer ersetzt").into(),
        };
        cx.notify();
    }

    /// Replaces in every open tab at once; each tab keeps its own undo.
    pub fn replace_all_open(&mut self, _: &ReplaceAllOpen, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.find.query(cx);
        let Ok(Some(search)) = query.compile() else { return };
        let template = self.find.replacement(cx);
        let (mut total, mut tabs) = (0, 0);
        for ix in 0..self.docs.len() {
            let text = self.docs[ix].text(cx);
            let (new_text, count) = find::replace_all(&text, &search, &template, self.find.preserve_case);
            if count == 0 || new_text == text {
                continue;
            }
            self.make_live(ix, window, cx);
            if let Body::Live(pane, _) = &self.docs[ix].body {
                let editor = pane.read(cx).state.clone();
                editor.update(cx, |editor, cx| editor.replace_all(new_text, window, cx));
            }
            let id = self.docs[ix].id.clone();
            self.changed(&id, cx);
            total += count;
            tabs += 1;
        }
        self.refresh_matches(cx);
        self.find.info = format!("{total} Treffer in {tabs} Tabs ersetzt").into();
        cx.notify();
    }

    // ---- find all -----------------------------------------------------------

    fn collect_open(&mut self, only_active: bool, cx: &mut Context<Self>) -> Option<Results> {
        let query = self.find.query(cx);
        let search = match query.compile() {
            Ok(Some(search)) => search,
            Ok(None) => return None,
            Err(problem) => {
                self.find.info = problem.into();
                self.find.error = true;
                return None;
            }
        };
        let scope = if only_active { "in aktueller Datei" } else { "in allen geöffneten Dateien" };
        let mut results = Results::new(format!("Suche „{}“ {scope}", query.text), query);
        let range = if only_active { self.active..self.active + 1 } else { 0..self.docs.len() };
        for doc in &self.docs[range] {
            let text = doc.text(cx);
            let hits = find::hits(&text, &find::find_all(&text, &search));
            if !hits.is_empty() {
                let label = doc.file.as_ref().map_or_else(|| doc.name.clone(), |f| f.path.display().to_string());
                results.groups.push(Group { target: Target::Doc(doc.id.clone()), label, hits });
            }
        }
        results.summary = results.count_line();
        results.rebuild_rows();
        Some(results)
    }

    fn show_results(&mut self, results: Results, cx: &mut Context<Self>) {
        self.find.info = results.count_line().into();
        self.find.results = Some(results);
        self.find.results_open = true;
        self.find.list_scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    pub fn find_all_current(&mut self, _: &FindAllInCurrent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.find.open {
            return self.open_bar(BarMode::Find, window, cx);
        }
        if let Some(results) = self.collect_open(true, cx) {
            self.show_results(results, cx);
        }
    }

    pub fn find_all_open(&mut self, _: &FindAllInOpen, window: &mut Window, cx: &mut Context<Self>) {
        if !self.find.open {
            return self.open_bar(BarMode::Find, window, cx);
        }
        if let Some(results) = self.collect_open(false, cx) {
            self.show_results(results, cx);
        }
    }

    // ---- find in files ------------------------------------------------------

    /// The folder of the active file, for a first "In Dateien suchen".
    fn active_folder(&self) -> Option<PathBuf> {
        self.docs
            .get(self.active)
            .and_then(|d| d.file.as_ref())
            .and_then(|f| f.path.parent().map(Path::to_path_buf))
            .or_else(dirs::document_dir)
    }

    pub fn find_in_files(&mut self, _: &FindInFiles, window: &mut Window, cx: &mut Context<Self>) {
        if !self.find.open || self.find.mode != BarMode::Files {
            return self.open_bar(BarMode::Files, window, cx);
        }
        let query = self.find.query(cx);
        let root = self.find.folder_input.read(cx).value().trim().to_string();
        if query.text.is_empty() {
            return;
        }
        if root.is_empty() || !Path::new(&root).is_dir() {
            self.find.info = "Diesen Ordner gibt es nicht.".into();
            self.find.error = true;
            return cx.notify();
        }
        let include = self.find.include_input.read(cx).value().to_string();
        let exclude = self.find.exclude_input.read(cx).value().to_string();
        let request = match query.files_request("panel", &root, &include, &exclude) {
            Ok(request) => request,
            Err(problem) => {
                self.find.info = problem.into();
                self.find.error = true;
                return cx.notify();
            }
        };
        self.find.error = false;
        let mut results = Results::new(format!("Suche „{}“ in {root}", query.text), query);
        results.running = true;
        results.summary = "Sucht …".into();
        self.show_results(results, cx);
        self.find.info = "Sucht …".into();

        let searches = self.find.searches.clone();
        let cancelled = searches.begin("panel");
        let (sender, receiver) = async_channel::unbounded::<SearchEvent>();
        let walk = cx.background_spawn(async move {
            let outcome = uwunotes_search::run(&request, &cancelled, |event| {
                sender.send_blocking(event).ok();
            });
            searches.finish("panel", &cancelled);
            sender.send_blocking(SearchEvent::done(&outcome)).ok();
        });
        let root = PathBuf::from(root);
        // Replacing the task drops the receiver of an older search, whose walk
        // was already cancelled by `begin`.
        self.find.run = Some(cx.spawn(async move |this, cx| {
            let _walk = walk;
            while let Ok(event) = receiver.recv().await {
                let done = matches!(event, SearchEvent::Done { .. });
                let alive = this.update(cx, |this, cx| this.absorb(event, &root, cx));
                if done || alive.is_err() {
                    break;
                }
            }
        }));
    }

    fn absorb(&mut self, event: SearchEvent, root: &Path, cx: &mut Context<Self>) {
        let Some(results) = self.find.results.as_mut() else { return };
        match event {
            SearchEvent::File { path, matches } => {
                let path = PathBuf::from(path);
                let mut hits = Vec::with_capacity(matches.len());
                let mut previous_line = 0;
                let mut ordinal = 0;
                for m in matches {
                    let line = m.line as usize;
                    ordinal = if line == previous_line { ordinal + 1 } else { 0 };
                    previous_line = line;
                    let mark = find::utf16_to_bytes(&m.preview, m.start, m.end);
                    let column = m.preview[..mark.start].chars().count() + 1;
                    hits.push(Hit { line, column, ordinal, preview: m.preview.replace('\t', " "), mark });
                }
                let label = display_relative(&path, root);
                results.groups.push(Group { target: Target::File(path), label, hits });
                results.summary = format!("Sucht … {}", results.count_line());
            }
            SearchEvent::Done { truncated, skipped, error, .. } => {
                results.running = false;
                results.summary = match error {
                    Some(error) => format!("Fehler: {error}"),
                    None => {
                        let mut line = results.count_line();
                        if truncated {
                            line += &format!(" · nach {} Treffern abgebrochen", find::MAX_FILE_MATCHES);
                        }
                        if skipped > 0 {
                            line += &format!(" · {skipped} Dateien nicht lesbar");
                        }
                        line
                    }
                };
                self.find.info = results.summary.clone().into();
            }
        }
        results.rebuild_rows();
        cx.notify();
    }

    pub fn stop_search(&mut self, _: &StopSearch, _: &mut Window, cx: &mut Context<Self>) {
        self.find.searches.cancel("panel");
        cx.notify();
    }

    // ---- the result list ----------------------------------------------------

    pub fn toggle_results(&mut self, _: &ToggleResults, _: &mut Window, cx: &mut Context<Self>) {
        self.find.results_open = !self.find.results_open && self.find.results.is_some();
        cx.notify();
    }

    fn close_results(&mut self, cx: &mut Context<Self>) {
        self.find.results_open = false;
        cx.notify();
    }

    fn click_row(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(results) = self.find.results.as_mut() else { return };
        match results.rows.get(row).copied() {
            Some(Row::Header(g)) => {
                if !results.collapsed.remove(&g) {
                    results.collapsed.insert(g);
                }
                results.rebuild_rows();
                cx.notify();
            }
            Some(Row::Hit(g, h)) => {
                results.selected = Some(row);
                self.jump(g, h, window, cx);
            }
            None => {}
        }
    }

    /// Opens the file of a hit (or switches to its tab) and selects the match.
    fn jump(&mut self, g: usize, h: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(results) = self.find.results.as_ref() else { return };
        let group = &results.groups[g];
        let hit = group.hits[h].clone();
        let search = results.query.compile().ok().flatten();
        let ix = match &group.target {
            Target::Doc(id) => self.docs.iter().position(|d| &d.id == id),
            Target::File(path) => {
                let path = path.clone();
                self.open_path(path.clone(), window, cx);
                self.docs.iter().position(|d| d.file.as_ref().is_some_and(|f| f.path == path))
            }
        };
        let Some(ix) = ix else {
            self.status = "Der Tab dieses Treffers ist geschlossen.".into();
            return cx.notify();
        };
        if ix != self.active {
            self.activate(ix, window, cx);
        }
        let Some(editor) = self.active_editor(cx) else { return };
        let text = editor.read(cx).value().to_string();
        let range = find::locate(&text, search.as_ref(), hit.line, hit.ordinal);
        editor.update(cx, |editor, cx| {
            editor.set_selected_range(range, cx);
            editor.focus(window, cx);
        });
        self.refresh_matches(cx);
        cx.notify();
    }

    fn step_result(&mut self, backwards: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(results) = self.find.results.as_mut() else { return };
        let hit_rows: Vec<usize> = (0..results.rows.len()).filter(|&r| matches!(results.rows[r], Row::Hit(..))).collect();
        if hit_rows.is_empty() {
            return;
        }
        let next = match (results.selected, backwards) {
            (None, false) => hit_rows[0],
            (None, true) => *hit_rows.last().unwrap(),
            (Some(current), false) => hit_rows.iter().copied().find(|&r| r > current).unwrap_or(hit_rows[0]),
            (Some(current), true) => hit_rows.iter().rev().copied().find(|&r| r < current).unwrap_or(*hit_rows.last().unwrap()),
        };
        self.find.results_open = true;
        self.find.list_scroll.scroll_to_item(next, ScrollStrategy::Center);
        self.click_row(next, window, cx);
    }

    pub fn next_result(&mut self, _: &NextResult, window: &mut Window, cx: &mut Context<Self>) {
        self.step_result(false, window, cx);
    }

    pub fn previous_result(&mut self, _: &PreviousResult, window: &mut Window, cx: &mut Context<Self>) {
        self.step_result(true, window, cx);
    }

    // ---- view ---------------------------------------------------------------

    fn insert_into(&mut self, replace_field: bool, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let input = if replace_field { self.find.replace_input.clone() } else { self.find.query_input.clone() };
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.replace(text, window, cx);
        });
        if replace_field {
            self.replacement_changed(window, cx);
        } else {
            self.query_changed(window, cx);
        }
    }

    fn toggle_button(
        &self,
        id: &'static str,
        label: &'static str,
        tooltip: &'static str,
        on: bool,
        flip: fn(&mut FindState),
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(id).label(label).xsmall().ghost().toggled(on).tooltip(tooltip).on_click(cx.listener(
            move |this, _, window, cx| {
                flip(&mut this.find);
                this.query_changed(window, cx);
            },
        ))
    }

    pub fn render_find_bar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, border, danger, bar) = (theme.muted_foreground, theme.border, theme.danger, theme.tab_bar);
        let find = &self.find;
        let mode = find.mode;
        let entity = cx.entity().downgrade();
        let query = find.query(cx);
        let describe = query.describe();
        let preview = if mode == BarMode::Replace && !query.text.is_empty() {
            self.replace_preview(&query, cx)
        } else {
            None
        };

        let blocks = Button::new("blocks").label("Bausteine").xsmall().outline().dropdown_caret(true).dropdown_menu({
            let entity = entity.clone();
            move |mut menu, _, _| {
                for spec in BLOCKS.iter() {
                    let entity = entity.clone();
                    let text = simple_pattern::block_text(spec.id, false, if spec.name == "EinsVon" { "a|b" } else { "" });
                    menu = menu.item(PopupMenuItem::new(format!("{} – {}", spec.label, spec.hint)).on_click(move |_, window, cx| {
                        entity.update(cx, |this, cx| this.insert_into(false, text.clone(), window, cx)).ok();
                    }));
                }
                menu
            }
        });
        let calc = Button::new("calc").label("Rechnen").xsmall().outline().dropdown_caret(true).dropdown_menu({
            let entity = entity.clone();
            move |mut menu, _, _| {
                for (text, label) in [
                    ("{1}", "{1} – Text des 1. Bausteins"),
                    ("{1+1}", "{1+1} – Zahl plus 1 (auch {2-1}, {1+100})"),
                    ("{Nr}", "{Nr} – zählt 1, 2, 3 …"),
                    ("{Nr:100}", "{Nr:100} – zählt ab 100"),
                    ("{0}", "{0} – der ganze Treffer"),
                    ("{Zeilenumbruch}", "Zeilenumbruch"),
                    ("{Tab}", "Tabulator"),
                ] {
                    let entity = entity.clone();
                    menu = menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        entity.update(cx, |this, cx| this.insert_into(true, text.to_owned(), window, cx)).ok();
                    }));
                }
                menu
            }
        });

        let tabs = TabBar::new("find-kind")
            .segmented()
            .small()
            .selected_index(if find.regex { 1 } else { 0 })
            .on_click(cx.listener(|this, ix: &usize, window, cx| {
                this.find.regex = *ix == 1;
                this.query_changed(window, cx);
            }))
            .children([Tab::new().label("Einfach"), Tab::new().label("Regex")]);

        let scopes = TabBar::new("find-mode")
            .underline()
            .small()
            .selected_index(match mode {
                BarMode::Find => 0,
                BarMode::Replace => 1,
                BarMode::Files => 2,
            })
            .on_click(cx.listener(|this, ix: &usize, window, cx| {
                this.find.mode = [BarMode::Find, BarMode::Replace, BarMode::Files][*ix];
                if this.find.mode == BarMode::Files && this.find.folder_input.read(cx).value().is_empty() {
                    if let Some(folder) = this.active_folder() {
                        this.find.folder_input.update(cx, |input, cx| input.set_value(folder.display().to_string(), window, cx));
                    }
                }
                cx.notify();
            }))
            .children([Tab::new().label("Suchen"), Tab::new().label("Ersetzen"), Tab::new().label("In Dateien")]);

        let options = h_flex()
            .gap_1()
            .child(self.toggle_button("case", "Aa", "Groß-/Kleinschreibung beachten", find.case_sensitive, |f| f.case_sensitive = !f.case_sensitive, cx))
            .child(self.toggle_button("word", "Wort", "Nur ganze Wörter", find.whole_word, |f| f.whole_word = !f.whole_word, cx));

        let mut first_row = h_flex()
            .gap_2()
            .items_center()
            .child(tabs)
            .child(div().flex_1().min_w(px(220.)).child(Input::new(&find.query_input).small()))
            .when(!find.regex, |row| row.child(blocks))
            .child(options);
        first_row = match mode {
            BarMode::Files => first_row.child(
                Button::new("files-go")
                    .label(if find.results.as_ref().is_some_and(|r| r.running) { "Läuft …" } else { "Suchen" })
                    .xsmall()
                    .primary()
                    .on_click(cx.listener(|this, _, window, cx| this.find_in_files(&FindInFiles, window, cx))),
            ),
            _ => first_row
                .child(Button::new("prev").icon(IconName::ArrowUp).xsmall().ghost().tooltip("Vorheriger (Umschalt+F3)").on_click(
                    cx.listener(|this, _, window, cx| this.step(true, window, cx)),
                ))
                .child(Button::new("next").icon(IconName::ArrowDown).xsmall().ghost().tooltip("Nächster (F3)").on_click(
                    cx.listener(|this, _, window, cx| this.step(false, window, cx)),
                ))
                .child(
                    Button::new("all-current")
                        .label("Alle finden")
                        .xsmall()
                        .outline()
                        .tooltip("Alle Treffer der aktuellen Datei in der Ergebnisliste")
                        .on_click(cx.listener(|this, _, window, cx| this.find_all_current(&FindAllInCurrent, window, cx))),
                )
                .child(
                    Button::new("all-open")
                        .label("In allen offenen")
                        .xsmall()
                        .outline()
                        .tooltip("Alle Treffer aller geöffneten Dateien in der Ergebnisliste")
                        .on_click(cx.listener(|this, _, window, cx| this.find_all_open(&FindAllInOpen, window, cx))),
                ),
        };
        first_row = first_row.child(
            Button::new("close-find")
                .icon(IconName::Close)
                .xsmall()
                .ghost()
                .tooltip("Schließen (Esc)")
                .on_click(cx.listener(|this, _, window, cx| this.close_find(&CloseFind, window, cx))),
        );

        let info = div()
            .text_xs()
            .text_color(if find.error { danger } else { muted })
            .child(find.info.clone());
        let mut panel = v_flex()
            .id("find-bar")
            .key_context("FindBar")
            .on_action(cx.listener(Self::escape_in_bar))
            .on_action(cx.listener(Self::close_find))
            .gap_1()
            .px_2()
            .py_1()
            .bg(bar)
            .border_b_1()
            .border_color(border)
            .child(h_flex().gap_3().items_center().child(scopes).child(info))
            .child(first_row);

        if mode == BarMode::Replace {
            panel = panel.child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().flex_1().min_w(px(220.)).child(Input::new(&find.replace_input).small()))
                    .when(!find.regex, |row| row.child(calc))
                    .child(self.toggle_button("keep-case", "Aa→Aa", "Groß-/Kleinschreibung des Treffers übernehmen", find.preserve_case, |f| f.preserve_case = !f.preserve_case, cx))
                    .child(
                        Button::new("replace-one")
                            .label("Ersetzen")
                            .xsmall()
                            .outline()
                            .on_click(cx.listener(|this, _, window, cx| this.replace_next(&ReplaceNext, window, cx))),
                    )
                    .child(
                        Button::new("replace-all")
                            .label("Alle ersetzen")
                            .xsmall()
                            .primary()
                            .on_click(cx.listener(|this, _, window, cx| this.replace_all(&ReplaceAll, window, cx))),
                    )
                    .child(
                        Button::new("replace-all-open")
                            .label("In allen offenen")
                            .xsmall()
                            .outline()
                            .tooltip("In jedem geöffneten Tab ersetzen")
                            .on_click(cx.listener(|this, _, window, cx| this.replace_all_open(&ReplaceAllOpen, window, cx))),
                    ),
            );
        }
        if mode == BarMode::Files {
            panel = panel.child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().flex_1().min_w(px(220.)).child(Input::new(&find.folder_input).small()))
                    .child(
                        Button::new("pick-folder")
                            .label("Ordner …")
                            .xsmall()
                            .outline()
                            .on_click(cx.listener(|this, _, window, cx| this.pick_folder(window, cx))),
                    )
                    .child(div().w(px(180.)).child(Input::new(&find.include_input).small()))
                    .child(div().w(px(140.)).child(Input::new(&find.exclude_input).small())),
            );
        }
        let explain = match (&preview, describe) {
            (Some((from, to)), _) => Some(format!("Vorschau: „{from}“ → „{to}“")),
            (None, Some(sentence)) => Some(sentence),
            (None, None) => None,
        };
        panel.children(explain.map(|line| div().text_xs().text_color(muted).child(line)))
    }

    fn replace_preview(&self, query: &Query, cx: &App) -> Option<(String, String)> {
        let search = query.compile().ok().flatten()?;
        let doc = self.docs.get(self.active)?;
        let text = doc.text(cx);
        let from = match &doc.body {
            Body::Live(pane, _) => pane.read(cx).state.read(cx).selected_range().start,
            Body::Parked(_) | Body::Large(_) => 0,
        };
        find::replace_preview(&text, &search, &self.find.replacement(cx), from, self.find.preserve_case)
    }

    fn pick_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: None });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(mut picked))) = picked.await {
                if let Some(folder) = picked.pop() {
                    this.update_in(cx, |this, window, cx| {
                        this.find.folder_input.update(cx, |input, cx| input.set_value(folder.display().to_string(), window, cx));
                    })
                    .ok();
                }
            }
        })
        .detach();
    }

    pub fn render_results(&mut self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if !self.find.results_open {
            return None;
        }
        let results = self.find.results.as_ref()?;
        let theme = cx.theme();
        let (muted, border, bar, hover, active, mark_bg, head) =
            (theme.muted_foreground, theme.border, theme.tab_bar, theme.list_hover, theme.list_active, theme.warning.opacity(0.4), theme.list_head);
        let rows = results.rows.len();
        let running = results.running;
        let header = h_flex()
            .px_2()
            .py_0p5()
            .gap_2()
            .items_center()
            .bg(bar)
            .border_t_1()
            .border_b_1()
            .border_color(border)
            .text_xs()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(results.title.clone()))
            .child(div().text_color(muted).child(results.summary.clone()))
            .child(div().flex_1())
            .when(running, |row| {
                row.child(
                    Button::new("stop-search")
                        .label("Abbrechen")
                        .xsmall()
                        .ghost()
                        .on_click(cx.listener(|this, _, window, cx| this.stop_search(&StopSearch, window, cx))),
                )
            })
            .child(
                Button::new("close-results")
                    .icon(IconName::Close)
                    .xsmall()
                    .ghost()
                    .tooltip("Ergebnisliste schließen (F7)")
                    .on_click(cx.listener(|this, _, _, cx| this.close_results(cx))),
            );

        let entity = cx.entity();
        let list = uniform_list("search-results", rows, move |range, _, cx| {
            let this = entity.read(cx);
            let Some(results) = this.find.results.as_ref() else { return Vec::new() };
            range
                .map(|row| {
                    let base = h_flex()
                        .id(row)
                        .w_full()
                        .px_2()
                        .h(px(20.))
                        .gap_2()
                        .items_center()
                        .text_xs()
                        .cursor_pointer()
                        .hover(|style| style.bg(hover))
                        .when(results.selected == Some(row), |el| el.bg(active));
                    let entity = entity.clone();
                    let base = base.on_click(move |_, window, cx| {
                        entity.update(cx, |this, cx| this.click_row(row, window, cx));
                    });
                    match results.rows[row] {
                        Row::Header(g) => {
                            let group = &results.groups[g];
                            let arrow = if results.collapsed.contains(&g) { "▸" } else { "▾" };
                            base.bg(head)
                                .child(format!("{arrow} {}", group.label))
                                .child(div().text_color(muted).child(format!("({} Treffer)", group.hits.len())))
                                .into_any_element()
                        }
                        Row::Hit(g, h) => {
                            let hit = &results.groups[g].hits[h];
                            let mark = hit.mark.clone();
                            let highlights = if mark.is_empty() {
                                Vec::new()
                            } else {
                                vec![(mark, HighlightStyle { background_color: Some(mark_bg), font_weight: Some(FontWeight::BOLD), ..Default::default() })]
                            };
                            base.pl_6()
                                .child(div().w(px(70.)).flex_none().text_color(muted).child(format!("Zeile {}", hit.line)))
                                .child(
                                    div()
                                        .flex_1()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .child(StyledText::new(hit.preview.clone()).with_highlights(highlights)),
                                )
                                .into_any_element()
                        }
                    }
                })
                .collect()
        })
        .track_scroll(&self.find.list_scroll)
        .flex_1();

        Some(v_flex().h(px(220.)).flex_none().child(header).child(list))
    }
}

/// A selection put into the Regex tab is meant literally.
fn regex_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if r"\.+*?()|[]{}^$#&-~".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    // Not super::*: GPUI's own 	est attribute would shadow the standard one.
    use super::{query_chips, regex_escape, replacement_chips};

    #[test]
    fn blocks_become_chips_with_their_number() {
        let content = query_chips("Gi{Zahl}/{Zahl?} {Wort}");
        let labels: Vec<_> = content.tokens().iter().map(|t| t.token().label().to_string()).collect();
        assert_eq!(labels, vec!["Zahl (1)", "Zahl? (2)", "Wort (3)"]);
        assert_eq!(content.text().as_ref(), "Gi{Zahl}/{Zahl?} {Wort}");
    }

    #[test]
    fn plain_braces_stay_text() {
        assert!(query_chips(r#"{"a": 1}"#).tokens().is_empty());
    }

    #[test]
    fn replacement_refs_become_chips() {
        let content = replacement_chips("Gi{1}/{2+10} #{Nr} {3}", 2);
        let labels: Vec<_> = content.tokens().iter().map(|t| t.token().label().to_string()).collect();
        assert_eq!(labels, vec!["1", "2 + 10", "Nr"]);
    }

    #[test]
    fn a_selection_is_literal_in_the_regex_tab() {
        assert_eq!(regex_escape("a.b(c)"), r"a\.b\(c\)");
    }
}
