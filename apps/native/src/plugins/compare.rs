//! Vergleichen: the tab against its file on disk, or against the last git
//! commit. The result is a panel under the editor with the kit's diff view
//! (side by side), F8 and Umschalt+F8 jump between the differences.
//!
//! The diff is taken when the command is chosen and again with
//! "Aktualisieren"; typing does not redo it on every keystroke.

use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::{Diff, DiffFile, DiffMode, DiffState};
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, IconName, Sizable as _};
use gpui_kit::*;

use super::text::{change_count, unified_patch};
use super::*;
use crate::notes::Notes;

/// The other side: the file as saved, or as in the last commit.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Against {
    Disk,
    Git,
}

impl Against {
    fn label(self) -> &'static str {
        match self {
            Self::Disk => "gespeicherte Datei",
            Self::Git => "letzter Git-Stand",
        }
    }
}

pub struct ComparePanel {
    doc_id: String,
    against: Against,
    other: String,
    summary: SharedString,
    diff: Option<Entity<DiffState>>,
}

const GIT_LIMIT: usize = 16 * 1024 * 1024;
const GIT_TIMEOUT: Duration = Duration::from_secs(10);

fn active_path(notes: &Notes) -> Option<(PathBuf, String)> {
    notes.active_file().map(|f| (f.path.clone(), f.encoding.clone()))
}

pub fn with_disk(notes: &mut Notes, _: &CompareWithDisk, window: &mut Window, cx: &mut Context<Notes>) {
    let Some((path, encoding)) = active_path(notes) else {
        notes.set_status("Dieser Tab hat noch keine Datei zum Vergleichen.", cx);
        return;
    };
    match uwunotes_fs::read_file(&path, Some(&encoding)) {
        Ok(loaded) => show(notes, Against::Disk, loaded.text, window, cx),
        Err(error) => notes.set_status(format!("Die Datei ließ sich nicht lesen: {error}"), cx),
    }
}

pub fn with_git(notes: &mut Notes, _: &CompareWithGit, window: &mut Window, cx: &mut Context<Notes>) {
    let Some((path, encoding)) = active_path(notes) else {
        notes.set_status("Dieser Tab hat noch keine Datei zum Vergleichen.", cx);
        return;
    };
    notes.set_status("Git-Stand wird gelesen…", cx);
    let read = cx.background_spawn(async move {
        let bytes = uwunotes_git::head_bytes(&path, GIT_LIMIT, GIT_TIMEOUT).map_err(|e| e.message())?;
        let encoding = uwunotes_fs::by_label(&encoding).unwrap_or_else(|| uwunotes_fs::detect(&bytes).encoding);
        let bom = uwunotes_fs::encoding::bom_encoding(&bytes).is_some();
        Ok::<String, &'static str>(uwunotes_fs::normalise(&uwunotes_fs::decode(&bytes, encoding, bom).0))
    });
    cx.spawn_in(window, async move |this, cx| {
        let result = read.await;
        this.update_in(cx, |notes, window, cx| match result {
            Ok(text) => show(notes, Against::Git, text, window, cx),
            Err(message) => notes.set_status(message, cx),
        })
        .ok();
    })
    .detach();
}

fn show(notes: &mut Notes, against: Against, other: String, _window: &mut Window, cx: &mut Context<Notes>) {
    let Some(doc_id) = notes.active_doc_id() else { return };
    notes.plugins.compare = Some(ComparePanel { doc_id, against, other, summary: SharedString::default(), diff: None });
    refresh(notes, cx);
}

/// Takes the diff again, against the text the panel was opened with.
pub fn refresh(notes: &mut Notes, cx: &mut Context<Notes>) {
    let Some(panel) = notes.plugins.compare.as_ref() else { return };
    let Some(editor) = notes.editor_of(&panel.doc_id, cx) else {
        notes.plugins.compare = None;
        cx.notify();
        return;
    };
    let current = editor.read(cx).value().to_string();
    let name = notes.doc_name(&panel.doc_id).unwrap_or_default();
    let panel = notes.plugins.compare.as_mut().expect("checked above");
    let other_name = format!("{name} ({})", panel.against.label());
    match unified_patch(&panel.other, &current, &other_name, &name) {
        None => {
            panel.summary = format!("Keine Unterschiede zur {}.", panel.against.label()).into();
            panel.diff = None;
        }
        Some(patch) => {
            let count = change_count(&panel.other, &current);
            panel.summary = format!(
                "{count} {} zur {} · F8 nächster, Umschalt+F8 voriger",
                if count == 1 { "Unterschied" } else { "Unterschiede" },
                panel.against.label()
            )
            .into();
            let files = DiffFile::parse(&patch).unwrap_or_default();
            match &panel.diff {
                Some(diff) => diff.update(cx, |state, cx| state.set_files(files, cx)),
                None => panel.diff = Some(cx.new(|cx| DiffState::new(files, cx).with_mode(DiffMode::Split))),
            }
        }
    }
    cx.notify();
}

pub fn next(notes: &mut Notes, _: &NextDifference, _: &mut Window, cx: &mut Context<Notes>) {
    if let Some(diff) = notes.plugins.compare.as_ref().and_then(|p| p.diff.clone()) {
        diff.update(cx, |state, cx| state.next_change(cx));
    }
}

pub fn previous(notes: &mut Notes, _: &PreviousDifference, _: &mut Window, cx: &mut Context<Notes>) {
    if let Some(diff) = notes.plugins.compare.as_ref().and_then(|p| p.diff.clone()) {
        diff.update(cx, |state, cx| state.previous_change(cx));
    }
}

pub fn close(notes: &mut Notes, _: &CloseCompare, _: &mut Window, cx: &mut Context<Notes>) {
    notes.plugins.compare = None;
    cx.notify();
}

pub fn render(panel: &ComparePanel, cx: &mut Context<Notes>) -> impl IntoElement {
    let border = cx.theme().border;
    let header = h_flex()
        .gap_1()
        .px_2()
        .py_1()
        .border_t_1()
        .border_b_1()
        .border_color(border)
        .child(div().flex_1().text_sm().child(panel.summary.clone()))
        .child(
            Button::new("compare-previous")
                .ghost()
                .xsmall()
                .icon(IconName::ChevronUp)
                .tooltip("Voriger Unterschied (Umschalt+F8)")
                .on_click(cx.listener(|n, _, w, cx| previous(n, &PreviousDifference, w, cx))),
        )
        .child(
            Button::new("compare-next")
                .ghost()
                .xsmall()
                .icon(IconName::ChevronDown)
                .tooltip("Nächster Unterschied (F8)")
                .on_click(cx.listener(|n, _, w, cx| next(n, &NextDifference, w, cx))),
        )
        .child(
            Button::new("compare-refresh")
                .ghost()
                .xsmall()
                .label("Aktualisieren")
                .on_click(cx.listener(|n, _, _, cx| refresh(n, cx))),
        )
        .child(
            Button::new("compare-close")
                .ghost()
                .xsmall()
                .icon(IconName::Close)
                .tooltip("Vergleich schließen")
                .on_click(cx.listener(|n, _, w, cx| close(n, &CloseCompare, w, cx))),
        );
    v_flex()
        .h(relative(0.45))
        .min_h_0()
        .child(header)
        .children(panel.diff.as_ref().map(|diff| div().flex_1().min_h_0().child(Diff::new(diff).line_number(true))))
}
