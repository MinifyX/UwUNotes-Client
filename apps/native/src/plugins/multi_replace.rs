//! Mehrfach-Ersetzen: a list of replacements run one after another over the
//! tab (or only the selection), as one undo step. Each row is Einfach by
//! default, the plain-language patterns of the find bar (`{Zahl}`, `{Wort}`,
//! `{Datum}` …; `{1}` and `{Nr}` in the replacement), or a regular expression.
//!
//! A window of its own, like the Tauri app's dialog; the rows are kept in the
//! settings, so the list is still there next time.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, IconName, Sizable as _};
use gpui_kit::*;
use uwunotes_text::multi_replace::{self, Rule};
use uwunotes_text::simple_pattern::{describe_simple, has_blocks, BLOCKS};

use super::edit::put_text;
use super::*;
use crate::notes::Notes;
use crate::settings::AppSettings;

struct Row {
    rule: Rule,
    find: Entity<InputState>,
    replace: Entity<InputState>,
    count: Option<usize>,
    error: Option<SharedString>,
}

pub struct MultiReplace {
    notes: WeakEntity<Notes>,
    rows: Vec<Row>,
    only_selection: bool,
    status: SharedString,
    _subscriptions: Vec<Subscription>,
}

impl MultiReplace {
    fn new(notes: WeakEntity<Notes>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let stored = AppSettings::get(cx).plugins.multi_replace.clone();
        let rules = multi_replace::parse_rules(&stored).unwrap_or_default();
        let mut this = Self { notes, rows: Vec::new(), only_selection: false, status: SharedString::default(), _subscriptions: Vec::new() };
        for rule in rules {
            this.push_row(rule, window, cx);
        }
        if this.rows.is_empty() {
            this.push_row(Rule::default(), window, cx);
        }
        this
    }

    fn push_row(&mut self, rule: Rule, window: &mut Window, cx: &mut Context<Self>) {
        let find = cx.new(|cx| InputState::new(window, cx).placeholder("Suchen, z. B. {Zahl} Euro").default_value(rule.find.clone()));
        let replace = cx.new(|cx| InputState::new(window, cx).placeholder("Ersetzen durch, z. B. {1} €").default_value(rule.replace.clone()));
        for input in [&find, &replace] {
            self._subscriptions.push(cx.subscribe_in(input, window, |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.changed(cx);
                }
            }));
        }
        self.rows.push(Row { rule, find, replace, count: None, error: None });
    }

    /// The rows as rules, with what is typed in their fields.
    fn rules(&self, cx: &App) -> Vec<Rule> {
        self.rows
            .iter()
            .map(|row| Rule { find: row.find.read(cx).value().to_string(), replace: row.replace.read(cx).value().to_string(), ..row.rule.clone() })
            .collect()
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        let rules = self.rules(cx);
        for (row, error) in self.rows.iter_mut().zip(multi_replace::rule_errors(&rules)) {
            row.error = error.map(Into::into);
            row.count = None;
        }
        let json = multi_replace::rules_to_json(&rules);
        AppSettings::update(cx, |s| s.plugins.multi_replace = json);
        self.status = SharedString::default();
        cx.notify();
    }

    /// Runs the rows over the active tab; applies the result if `apply`.
    fn run(&mut self, apply: bool, window: &mut Window, cx: &mut Context<Self>) {
        let rules = self.rules(cx);
        if multi_replace::rule_errors(&rules).iter().any(Option::is_some) {
            self.status = "Eine Zeile hat ein ungültiges Muster, siehe rot markierte Zeile.".into();
            cx.notify();
            return;
        }
        let Some(notes) = self.notes.upgrade() else { return };
        let Some(editor) = notes.read(cx).active_editor(cx) else { return };
        let (text, selection) = {
            let state = editor.read(cx);
            (state.value().to_string(), state.selected_range())
        };
        let ranges = if self.only_selection && !selection.is_empty() { vec![selection] } else { vec![0..text.len()] };
        let result = multi_replace::run_rules(&text, &rules, &ranges, "");
        for (row, count) in self.rows.iter_mut().zip(&result.counts) {
            row.count = *count;
        }
        self.status = if result.capped {
            format!("Mehr als {} Ersetzungen, nichts geändert.", multi_replace::REPLACE_CAP).into()
        } else if apply && result.total > 0 {
            // The main window owns the editor; its window does the edit.
            let new = result.text.clone();
            let window_handle = notes.read(cx).window_handle();
            if let Some(handle) = window_handle {
                handle
                    .update(cx, |_, window, cx| put_text(&editor, &text, &new, None, window, cx))
                    .ok();
            }
            format!("{} Ersetzungen.", result.total).into()
        } else if apply {
            "Nichts gefunden.".into()
        } else {
            format!("{} Treffer.", result.total).into()
        };
        let _ = window;
        cx.notify();
    }
}

impl Render for MultiReplace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (background, foreground, muted, border, danger) =
            (theme.background, theme.foreground, theme.muted_foreground, theme.border, theme.danger);
        let rows = self.rows.iter().enumerate().map(|(ix, row)| {
            let find_text = row.find.read(cx).value().to_string();
            let explain = (!row.rule.regex && has_blocks(&find_text)).then(|| describe_simple(&find_text));
            let toggle = |label: &'static str, id: &'static str, checked: bool, set: fn(&mut Rule, bool)| {
                Checkbox::new((id, ix)).label(label).checked(checked).on_click(cx.listener(move |this, on: &bool, _, cx| {
                    set(&mut this.rows[ix].rule, *on);
                    this.changed(cx);
                }))
            };
            v_flex()
                .gap_1()
                .py_1()
                .border_b_1()
                .border_color(border)
                .child(
                    h_flex()
                        .gap_2()
                        .child(toggle("", "on", row.rule.enabled, |r, v| r.enabled = v))
                        .child(div().flex_1().child(Input::new(&row.find)))
                        .child("→")
                        .child(div().flex_1().child(Input::new(&row.replace)))
                        .child(div().w(px(70.)).text_xs().text_color(muted).child(match row.count {
                            Some(n) => format!("{n} Treffer"),
                            None => String::new(),
                        }))
                        .child(
                            Button::new(("remove", ix))
                                .ghost()
                                .xsmall()
                                .icon(IconName::Close)
                                .tooltip("Zeile entfernen")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.rows.remove(ix);
                                    if this.rows.is_empty() {
                                        this.push_row(Rule::default(), window, cx);
                                    }
                                    this.changed(cx);
                                })),
                        ),
                )
                .child(
                    h_flex()
                        .gap_3()
                        .pl_6()
                        .text_xs()
                        .child(toggle("Regulärer Ausdruck", "regex", row.rule.regex, |r, v| r.regex = v))
                        .child(toggle("Groß/klein beachten", "case", row.rule.case_sensitive, |r, v| r.case_sensitive = v))
                        .child(toggle("Ganzes Wort", "word", row.rule.whole_word, |r, v| r.whole_word = v)),
                )
                .children(row.error.clone().map(|e| div().pl_6().text_xs().text_color(danger).child(e)))
                .children(explain.map(|e| div().pl_6().text_xs().text_color(muted).child(e)))
        });
        let blocks = BLOCKS.iter().map(|b| format!("{{{}}}", b.name)).collect::<Vec<_>>().join(" ");
        v_flex()
            .size_full()
            .p_3()
            .gap_2()
            .bg(background)
            .text_color(foreground)
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(format!("Einfache Schreibweise: {blocks}. Im Ersetzen-Feld {{1}}, {{2}} … für die gefundenen Teile und {{Nr}} für eine laufende Nummer.")),
            )
            .child(div().id("rows").flex_1().min_h_0().overflow_y_scroll().children(rows))
            .child(
                h_flex()
                    .gap_2()
                    .child(Button::new("add").ghost().small().icon(IconName::Plus).label("Zeile").on_click(cx.listener(|this, _, window, cx| {
                        this.push_row(Rule::default(), window, cx);
                        this.changed(cx);
                    })))
                    .child(Checkbox::new("only-selection").label("Nur in der Auswahl").checked(self.only_selection).on_click(cx.listener(
                        |this, on: &bool, _, cx| {
                            this.only_selection = *on;
                            cx.notify();
                        },
                    )))
                    .child(div().flex_1().text_sm().child(self.status.clone()))
                    .child(Button::new("preview").small().label("Treffer zählen").on_click(cx.listener(|this, _, window, cx| this.run(false, window, cx))))
                    .child(Button::new("apply").primary().small().label("Alle ersetzen").on_click(cx.listener(|this, _, window, cx| this.run(true, window, cx)))),
            )
    }
}

pub fn open(notes: &mut Notes, _: &OpenMultiReplace, _: &mut Window, cx: &mut Context<Notes>) {
    if let Some(handle) = notes.plugins.multi_replace {
        if handle.update(cx, |_, window, _| window.activate_window()).is_ok() {
            return;
        }
    }
    let weak = cx.entity().downgrade();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(None, size(px(820.), px(480.)), cx)),
        ..Default::default()
    };
    let task = gpui_kit::open_window(options, cx, move |window, cx| {
        window.set_window_title("Mehrfach-Ersetzen – UwUNotes");
        cx.new(|cx| MultiReplace::new(weak, window, cx))
    });
    cx.spawn(async move |this, cx| {
        if let Ok((handle, _)) = task.await {
            this.update(cx, |notes, _| notes.plugins.multi_replace = Some(handle)).ok();
        }
    })
    .detach();
}
