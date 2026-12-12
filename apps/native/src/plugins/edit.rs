//! JSON, XML, Umwandeln and Spalten-Werkzeuge: commands that take the
//! selection (or the whole tab when nothing is selected), run it through
//! `uwunotes-text` and put the result back as one undo step. Problems and
//! results go to the status line, as a toast does in the Tauri app.

use std::ops::Range;

use gpui_kit::component::input::{EditorState, Input, InputEvent, InputState};
use gpui_kit::component::{h_flex, ActiveTheme as _};
use gpui_kit::*;
use uwunotes_text::{columns, convert, json, xml};

use super::text::{block_insert_points, block_rows, line_span, minimal_edit, replace_ranges};
use super::*;
use crate::notes::Notes;

/// The active editor's text and its selection ranges (sorted, never empty list).
fn read(editor: &Entity<EditorState>, cx: &App) -> (String, Vec<Range<usize>>) {
    let state = editor.read(cx);
    let mut selections: Vec<Range<usize>> = state.selections().into_iter().map(|(range, _)| range).collect();
    if selections.is_empty() {
        selections.push(state.selected_range());
    }
    selections.sort_by_key(|range| range.start);
    (state.value().to_string(), selections)
}

/// Puts `new` in place of `old` in `editor`, touching only what differs, and
/// selects `select` (a range in `new`) afterwards. The scroll position stays.
pub fn put_text(editor: &Entity<EditorState>, old: &str, new: &str, select: Option<Range<usize>>, window: &mut Window, cx: &mut App) {
    if old == new {
        return;
    }
    let (range, insert) = minimal_edit(old, new);
    editor.update(cx, |state, cx| {
        let scroll = state.scroll_offset();
        state.set_selected_range(range.clone(), cx);
        state.replace(insert.to_owned(), window, cx);
        state.set_scroll_offset(scroll, cx);
        let select = select.unwrap_or(range.start + insert.len()..range.start + insert.len());
        state.set_selected_range(select, cx);
    });
}

/// Runs `change` over the selection, or over everything when nothing is
/// selected. `Err` is a sentence for the status line; nothing changes then.
fn transform(notes: &mut Notes, window: &mut Window, cx: &mut Context<Notes>, change: impl FnOnce(&str) -> Result<String, String>) {
    let Some(editor) = notes.active_editor(cx) else { return };
    let (text, selections) = read(&editor, cx);
    let selection = selections[0].clone();
    let whole = selection.is_empty();
    let range = if whole { 0..text.len() } else { selection };
    match change(&text[range.clone()]) {
        Ok(result) => {
            let new = replace_ranges(&text, &[(range.clone(), result.clone())]);
            let select = (!whole).then(|| range.start..range.start + result.len());
            put_text(&editor, &text, &new, select, window, cx);
            // An earlier complaint no longer applies.
            notes.set_status("", cx);
        }
        Err(message) => notes.set_status(message, cx),
    }
}

/// Like [`transform`] but only reports.
fn inspect(notes: &mut Notes, cx: &mut Context<Notes>, check: impl FnOnce(&str) -> String) {
    let Some(editor) = notes.active_editor(cx) else { return };
    let (text, selections) = read(&editor, cx);
    let range = if selections[0].is_empty() { 0..text.len() } else { selections[0].clone() };
    let message = check(&text[range]);
    notes.set_status(message, cx);
}

fn json_error(text: &str, error: json::JsonError) -> String {
    let (line, column) = json::line_and_column(text, error.offset);
    format!("Kein gültiges JSON: {} (Zeile {line}, Spalte {column})", error.message)
}

fn json_print(text: &str, indent: &str, sort: bool) -> Result<String, String> {
    json::parse_json(text).map(|node| json::print_json(&node, indent, sort)).map_err(|e| json_error(text, e))
}

// ---- JSON / XML / Umwandeln -------------------------------------------------

pub fn json_format(notes: &mut Notes, _: &JsonFormat, window: &mut Window, cx: &mut Context<Notes>) {
    transform(notes, window, cx, |t| json_print(t, "  ", false));
}
pub fn json_sort(notes: &mut Notes, _: &JsonSort, window: &mut Window, cx: &mut Context<Notes>) {
    transform(notes, window, cx, |t| json_print(t, "  ", true));
}
pub fn json_minify(notes: &mut Notes, _: &JsonMinify, window: &mut Window, cx: &mut Context<Notes>) {
    transform(notes, window, cx, |t| json_print(t, "", false));
}
pub fn json_validate(notes: &mut Notes, _: &JsonValidate, _: &mut Window, cx: &mut Context<Notes>) {
    inspect(notes, cx, |t| match json::parse_json(t) {
        Ok(_) => "JSON ist gültig.".to_owned(),
        Err(error) => json_error(t, error),
    });
}
pub fn json_escape(notes: &mut Notes, _: &JsonEscape, window: &mut Window, cx: &mut Context<Notes>) {
    transform(notes, window, cx, |t| Ok(json::escape_json_string(t)));
}
pub fn json_unescape(notes: &mut Notes, _: &JsonUnescape, window: &mut Window, cx: &mut Context<Notes>) {
    transform(notes, window, cx, |t| {
        json::unescape_json_string(t.trim()).ok_or_else(|| "Das ist kein gültiger JSON-String.".to_owned())
    });
}

fn xml_print(text: &str, indent: &str) -> Result<String, String> {
    match xml::xml_problem(text) {
        Some(problem) => Err(format!("Kein wohlgeformtes XML: {problem}")),
        None => Ok(xml::format_xml(text, indent)),
    }
}
pub fn xml_format(notes: &mut Notes, _: &XmlFormat, window: &mut Window, cx: &mut Context<Notes>) {
    transform(notes, window, cx, |t| xml_print(t, "  "));
}
pub fn xml_minify(notes: &mut Notes, _: &XmlMinify, window: &mut Window, cx: &mut Context<Notes>) {
    transform(notes, window, cx, |t| xml_print(t, ""));
}
pub fn xml_validate(notes: &mut Notes, _: &XmlValidate, _: &mut Window, cx: &mut Context<Notes>) {
    inspect(notes, cx, |t| match xml::xml_problem(t) {
        None => "XML ist wohlgeformt.".to_owned(),
        Some(problem) => format!("Kein wohlgeformtes XML: {problem}"),
    });
}

pub fn url_encode(notes: &mut Notes, _: &UrlEncode, window: &mut Window, cx: &mut Context<Notes>) {
    transform(notes, window, cx, |t| Ok(convert::url_encode(t)));
}
pub fn url_decode(notes: &mut Notes, _: &UrlDecode, window: &mut Window, cx: &mut Context<Notes>) {
    transform(notes, window, cx, |t| convert::url_decode(t).ok_or_else(|| "Die Auswahl ist nicht gültig URL-kodiert.".to_owned()));
}
pub fn html_encode(notes: &mut Notes, _: &HtmlEncode, window: &mut Window, cx: &mut Context<Notes>) {
    transform(notes, window, cx, |t| Ok(convert::html_encode(t)));
}
pub fn html_decode(notes: &mut Notes, _: &HtmlDecode, window: &mut Window, cx: &mut Context<Notes>) {
    transform(notes, window, cx, |t| Ok(convert::html_decode(t)));
}

// ---- Spalten-Werkzeuge ------------------------------------------------------

pub fn align(notes: &mut Notes, action: &AlignColumns, window: &mut Window, cx: &mut Context<Notes>) {
    let Some(editor) = notes.active_editor(cx) else { return };
    let (text, selections) = read(&editor, cx);
    let span = if selections[0].is_empty() && selections.len() == 1 {
        0..text.len()
    } else {
        line_span(&text, selections[0].start..selections.last().map_or(0, |s| s.end))
    };
    let lines: Vec<&str> = text[span.clone()].split('\n').collect();
    let delimiter = delimiter(action.delimiter).unwrap_or_else(|| columns::guess_delimiter(&lines));
    let result = if action.align { columns::align_columns(&lines, delimiter) } else { columns::unalign_columns(&lines, delimiter) };
    let new = replace_ranges(&text, &[(span, result.join("\n"))]);
    put_text(&editor, &text, &new, None, window, cx);
    let done = if action.align { "ausgerichtet" } else { "nicht mehr ausgerichtet" };
    notes.set_status(format!("Spalten an „{}“ {done}.", delimiter.label()), cx);
}

fn sort_block(notes: &mut Notes, numeric: bool, descending: bool, window: &mut Window, cx: &mut Context<Notes>) {
    let Some(editor) = notes.active_editor(cx) else { return };
    let (text, selections) = read(&editor, cx);
    let Some((span, keys)) = block_rows(&text, &selections) else {
        notes.set_status("Bitte zuerst eine Blockauswahl über die Spalte ziehen (Alt + Ziehen) oder mehrere Zeilen markieren.", cx);
        return;
    };
    let lines: Vec<&str> = text[span.clone()].split('\n').collect();
    let sorted = columns::sort_by_keys(&lines, &keys, numeric, descending);
    let new = replace_ranges(&text, &[(span, sorted.join("\n"))]);
    put_text(&editor, &text, &new, None, window, cx);
}

pub fn sort_text_ascending(n: &mut Notes, _: &SortBlockAscending, w: &mut Window, cx: &mut Context<Notes>) {
    sort_block(n, false, false, w, cx);
}
pub fn sort_text_descending(n: &mut Notes, _: &SortBlockDescending, w: &mut Window, cx: &mut Context<Notes>) {
    sort_block(n, false, true, w, cx);
}
pub fn sort_numbers_ascending(n: &mut Notes, _: &SortBlockNumbersAscending, w: &mut Window, cx: &mut Context<Notes>) {
    sort_block(n, true, false, w, cx);
}
pub fn sort_numbers_descending(n: &mut Notes, _: &SortBlockNumbersDescending, w: &mut Window, cx: &mut Context<Notes>) {
    sort_block(n, true, true, w, cx);
}

pub fn sum(notes: &mut Notes, _: &SumSelection, _: &mut Window, cx: &mut Context<Notes>) {
    let Some(editor) = notes.active_editor(cx) else { return };
    let (text, selections) = read(&editor, cx);
    let texts: Vec<&str> = selections.iter().map(|s| &text[s.clone()]).collect();
    let message = match columns::totals(texts) {
        Some(t) => format!("Summe {} · Mittelwert {} · {} Zahlen", number(t.sum), number(t.average), t.count),
        None => "In der Auswahl stehen keine Zahlen.".to_owned(),
    };
    notes.set_status(message, cx);
}

/// German number format, at most ten fraction digits.
fn number(value: f64) -> String {
    let text = format!("{value:.10}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    let (int, frac) = text.split_once('.').unwrap_or((text, ""));
    let (sign, digits) = int.strip_prefix('-').map_or(("", int), |d| ("-", d));
    let mut grouped = String::new();
    for (ix, c) in digits.chars().enumerate() {
        if ix > 0 && (digits.len() - ix) % 3 == 0 {
            grouped.push('.');
        }
        grouped.push(c);
    }
    if frac.is_empty() { format!("{sign}{grouped}") } else { format!("{sign}{grouped},{frac}") }
}

// ---- the question bar (Zahlenreihe) -----------------------------------------

/// One line of input under the editor, for the commands that need a single
/// answer ("Zahlenreihe einfügen…"). Enter confirms, Escape or ✕ closes.
pub struct PromptBar {
    pub label: SharedString,
    pub input: Entity<InputState>,
    _subscription: Subscription,
}

pub fn insert_sequence(notes: &mut Notes, _: &InsertSequence, window: &mut Window, cx: &mut Context<Notes>) {
    let Some(editor) = notes.active_editor(cx) else { return };
    let (text, selections) = read(&editor, cx);
    if block_insert_points(&text, &selections).len() < 2 {
        notes.set_status("Für eine Zahlenreihe mehrere Zeilen markieren oder eine Blockauswahl ziehen.", cx);
        return;
    }
    let input = cx.new(|cx| InputState::new(window, cx).placeholder("Start und Schritt, z. B. 1 1 oder 001 5").default_value("1 1"));
    let subscription = cx.subscribe_in(&input, window, |notes, input, event: &InputEvent, window, cx| match event {
        InputEvent::PressEnter { .. } => {
            let answer = input.read(cx).value().to_string();
            confirm_sequence(notes, &answer, window, cx);
        }
        InputEvent::Blur => {}
        _ => {}
    });
    input.update(cx, |state, cx| state.focus(window, cx));
    notes.plugins.prompt = Some(PromptBar { label: "Zahlenreihe einfügen:".into(), input, _subscription: subscription });
    cx.notify();
}

fn confirm_sequence(notes: &mut Notes, answer: &str, window: &mut Window, cx: &mut Context<Notes>) {
    let Some(sequence) = columns::parse_sequence(answer) else {
        notes.set_status("Bitte eine ganze Zahl als Start und optional eine als Schritt eingeben.", cx);
        return;
    };
    notes.plugins.prompt = None;
    let Some(editor) = notes.active_editor(cx) else { return };
    let (text, selections) = read(&editor, cx);
    let points = block_insert_points(&text, &selections);
    let numbers = columns::sequence(sequence.start, sequence.step, sequence.width, points.len());
    let edits: Vec<(Range<usize>, String)> = points.into_iter().zip(numbers).collect();
    let new = replace_ranges(&text, &edits);
    put_text(&editor, &text, &new, None, window, cx);
    cx.notify();
}

pub fn close_prompt(notes: &mut Notes, window: &mut Window, cx: &mut Context<Notes>) {
    notes.plugins.prompt = None;
    if let Some(editor) = notes.active_editor(cx) {
        editor.update(cx, |state, cx| state.focus(window, cx));
    }
    cx.notify();
}

pub fn render_prompt(bar: &PromptBar, cx: &mut Context<Notes>) -> impl IntoElement {
    use gpui_kit::component::button::{Button, ButtonVariants as _};
    use gpui_kit::component::{IconName, Sizable as _};
    let border = cx.theme().border;
    h_flex()
        .gap_2()
        .px_2()
        .py_1()
        .border_t_1()
        .border_color(border)
        .on_key_down(cx.listener(|notes, event: &KeyDownEvent, window, cx| {
            if event.keystroke.key == "escape" {
                close_prompt(notes, window, cx);
            }
        }))
        .child(div().text_sm().child(bar.label.clone()))
        .child(div().flex_1().child(Input::new(&bar.input)))
        .child(
            Button::new("prompt-close")
                .ghost()
                .xsmall()
                .icon(IconName::Close)
                .tooltip("Schließen")
                .on_click(cx.listener(|notes, _, window, cx| close_prompt(notes, window, cx))),
        )
}

#[cfg(test)]
mod tests {
    use super::number;

    #[test]
    fn numbers_read_german() {
        assert_eq!(number(1234567.5), "1.234.567,5");
        assert_eq!(number(-12.0), "-12");
        assert_eq!(number(0.1 + 0.2), "0,3");
    }
}
