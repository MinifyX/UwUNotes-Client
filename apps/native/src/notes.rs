//! The main window: tabs, the editor of the active tab, the status line.
//!
//! Nothing typed is ever lost. Every change marks its tab and, a moment later,
//! parks the text as a draft and writes the session; closing the window or a
//! crash therefore costs nothing, and the window comes back as it was. A tab
//! closed with unsaved changes goes to the session's trash and can be brought
//! back with "Geschlossenen Tab wiederherstellen".

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

<<<<<<< HEAD
use gpui_kit::component::input::{EditorState, InputEvent};
=======
use gpui_kit::component::input::{Editor, EditorState, InputEvent};
>>>>>>> origin/feat/native-shell
use gpui_kit::component::menu::AppMenuBar;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{v_flex, ActiveTheme as _};
use uwu_gpui::{Button, ButtonSize, Icon, StatusBar, UwuTheme, UwuThemeExt as _};
use gpui_kit::*;
<<<<<<< HEAD
use uwunotes_editor::view::{EditorPane, LargeView};
use uwunotes_fs::{read_file, write_file, LargeFile};
=======
use uwunotes_fs::{read_file, write_file};
>>>>>>> origin/feat/native-shell
use uwunotes_session::{SessionStore, TrashNote};

use crate::menus::*;
use crate::session::{self, DocSnapshot, OnDisk, Restored};
use crate::settings::{AppSettings, Appearance, NyuMoment};

/// How long after the last keystroke the draft and the session are written.
const PERSIST_DELAY: Duration = Duration::from_millis(700);

enum Body {
    /// Restored but never shown: no editor yet, which keeps a start with
    /// dozens of notes as fast as a start with one.
    Parked(String),
<<<<<<< HEAD
    Live(Entity<EditorPane>, Subscription),
    /// Too big for the editor: shown read-only a screen at a time. Never
    /// dirty, so it is never saved, parked as a draft or trashed.
    Large(Entity<LargeView>),
=======
    Live(Entity<EditorState>, Subscription),
>>>>>>> origin/feat/native-shell
}

struct Doc {
    id: String,
    name: String,
    file: Option<OnDisk>,
    body: Body,
    dirty: bool,
    /// Changed since the last draft was written.
    draft_stale: bool,
}

impl Doc {
    fn text(&self, cx: &App) -> String {
        match &self.body {
            Body::Parked(text) => text.clone(),
<<<<<<< HEAD
            Body::Live(pane, _) => pane.read(cx).state.read(cx).value().to_string(),
            Body::Large(_) => String::new(),
=======
            Body::Live(editor, _) => editor.read(cx).value().to_string(),
>>>>>>> origin/feat/native-shell
        }
    }

    fn is_blank(&self, cx: &App) -> bool {
        self.file.is_none() && !self.dirty && self.text(cx).is_empty()
    }
}

enum Closed {
    File(PathBuf),
    Trashed(String),
}

pub struct Notes {
    menu_bar: Entity<AppMenuBar>,
    docs: Vec<Doc>,
    active: usize,
    store: Option<Rc<SessionStore>>,
    /// Unclaimed drafts may be deleted: the restore read every one it named.
    prune_allowed: bool,
    recent: Vec<String>,
    closed: Vec<Closed>,
    status: SharedString,
    title: String,
    persist_task: Option<Task<()>>,
    settings_window: Option<AnyWindowHandle>,
    probe: Option<(PathBuf, f64)>,
    _subscriptions: Vec<Subscription>,
}

impl Notes {
    pub fn new(
        store: Option<SessionStore>,
        restored: Option<Restored>,
        open: Vec<PathBuf>,
        inbox: async_channel::Receiver<Vec<PathBuf>>,
        probe: Option<(PathBuf, f64)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscriptions = vec![
            cx.observe_global_in::<AppSettings>(window, |this, window, cx| this.apply_settings(window, cx)),
            cx.observe_window_appearance(window, |_, window, cx| apply_appearance(window, cx)),
            // Quit, the window's close button, the OS shutting down: whatever
            // changed in the last moment before is written now.
            cx.on_app_quit(|this, cx| {
                this.persist(cx);
                async {}
            }),
        ];
        let mut this = Self {
            menu_bar: AppMenuBar::new(cx),
            docs: Vec::new(),
            active: 0,
            store: store.map(Rc::new),
            prune_allowed: restored.as_ref().is_none_or(|r| r.complete),
            recent: Vec::new(),
            closed: Vec::new(),
            status: SharedString::default(),
            title: String::new(),
            persist_task: None,
            settings_window: None,
            probe,
            _subscriptions: subscriptions,
        };

        if let Some(restored) = restored {
            this.recent = restored.recent;
            for doc in restored.docs {
                this.docs.push(Doc {
                    id: doc.id,
                    name: doc.name,
                    file: doc.file,
                    body: Body::Parked(doc.text),
                    dirty: doc.dirty,
                    // Already on disk as a draft (or a draft from the Tauri
                    // version, which this one writes into its own folder).
                    draft_stale: doc.dirty,
                });
            }
            if let Some(active) = restored.active {
                this.active = this.docs.iter().position(|d| d.id == active).unwrap_or(0);
            }
        }
        for path in open {
            this.open_path(path, window, cx);
        }
        if this.docs.is_empty() {
            this.new_note(&NewNote, window, cx);
        }
        this.activate(this.active, window, cx);
        apply_appearance(window, cx);
        this.rebuild_menus(cx);
        if this.docs.iter().any(|d| d.draft_stale) {
            this.schedule_persist(cx);
        }

        // Files from a second start, from "Open with" and from the Dock.
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(paths) = inbox.recv().await {
                let opened = this.update_in(cx, |this, window, cx| {
                    for path in paths {
                        this.open_path(path, window, cx);
                    }
                    window.activate_window();
                });
                if opened.is_err() {
                    break;
                }
            }
        })
        .detach();
        this
    }

    // ---- tabs -------------------------------------------------------------

    fn make_live(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
<<<<<<< HEAD
        let large = self
            .docs
            .get(ix)
            .filter(|d| !d.dirty && matches!(d.body, Body::Parked(_)))
            .and_then(|d| d.file.as_ref())
            .map(|f| f.path.clone())
            .filter(|p| session::is_large_file(p));
        if let Some(path) = large {
            match LargeFile::open(&path) {
                Ok(file) => self.docs[ix].body = Body::Large(cx.new(|cx| LargeView::new(file, cx))),
                Err(error) => self.status = format!("Öffnen fehlgeschlagen: {error}").into(),
            }
            return;
        }
        let Some(doc) = self.docs.get_mut(ix) else { return };
        let Body::Parked(text) = &mut doc.body else { return };
        let text = std::mem::take(text);
        // shortcut: Cisco configs are recognised by extension only; content
        // detection comes with uwunotes-text (PR #88).
        let language = uwunotes_editor::language_for(doc.file.as_ref().map(|f| f.path.as_path()), false);
=======
        let Some(doc) = self.docs.get_mut(ix) else { return };
        let Body::Parked(text) = &mut doc.body else { return };
        let text = std::mem::take(text);
        let language = doc
            .file
            .as_ref()
            .and_then(|f| f.path.extension())
            .map_or_else(|| "text".to_owned(), |e| e.to_string_lossy().to_lowercase());
>>>>>>> origin/feat/native-shell
        let settings = AppSettings::get(cx).clone();
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .line_number(settings.line_numbers)
                .soft_wrap(settings.soft_wrap)
                .searchable(true)
                .language(language)
                .default_value(text)
        });
<<<<<<< HEAD
        let pane = cx.new(|_| EditorPane::from_state(editor.clone()));
=======
>>>>>>> origin/feat/native-shell
        let id = doc.id.clone();
        let subscription = cx.subscribe_in(&editor, window, move |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                this.changed(&id, cx);
            }
        });
<<<<<<< HEAD
        doc.body = Body::Live(pane, subscription);
=======
        doc.body = Body::Live(editor, subscription);
>>>>>>> origin/feat/native-shell
    }

    fn activate(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.docs.is_empty() {
            return;
        }
        self.active = ix.min(self.docs.len() - 1);
        self.make_live(self.active, window, cx);
<<<<<<< HEAD
        match &self.docs[self.active].body {
            Body::Live(pane, _) => {
                let editor = pane.read(cx).state.clone();
                editor.update(cx, |editor, cx| editor.focus(window, cx));
            }
            Body::Large(view) => {
                let handle = view.focus_handle(cx);
                window.focus(&handle, cx);
            }
            Body::Parked(_) => {}
=======
        if let Body::Live(editor, _) = &self.docs[self.active].body {
            editor.update(cx, |editor, cx| editor.focus(window, cx));
>>>>>>> origin/feat/native-shell
        }
        self.status = SharedString::default();
        cx.notify();
    }

    fn push_doc(&mut self, doc: Doc, window: &mut Window, cx: &mut Context<Self>) {
        // Opening a file replaces the empty "neu 1" a fresh window starts with.
        if self.docs.len() == 1 && self.docs[0].is_blank(cx) {
            self.docs.clear();
        }
        self.docs.push(doc);
        self.activate(self.docs.len() - 1, window, cx);
        self.schedule_persist(cx);
    }

    fn changed(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(doc) = self.docs.iter_mut().find(|d| d.id == id) {
            doc.dirty = true;
            doc.draft_stale = true;
        }
        self.schedule_persist(cx);
        cx.notify();
    }

    fn new_note(&mut self, _: &NewNote, window: &mut Window, cx: &mut Context<Self>) {
        let name = session::untitled_name(self.docs.iter().map(|d| d.name.as_str()));
        self.docs.push(Doc { id: session::new_id(), name, file: None, body: Body::Parked(String::new()), dirty: false, draft_stale: false });
        self.activate(self.docs.len() - 1, window, cx);
        self.schedule_persist(cx);
    }

    pub fn open_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.docs.iter().position(|d| d.file.as_ref().is_some_and(|f| f.path == path)) {
            self.activate(ix, window, cx);
            return;
        }
<<<<<<< HEAD
        if session::is_large_file(&path) {
            session::remember(&mut self.recent, &path);
            self.rebuild_menus(cx);
            let file = OnDisk { path: path.clone(), encoding: "UTF-8".into(), bom: false, eol: Default::default(), stamp: None };
            let doc = Doc { id: session::new_id(), name: session::file_name(&path), body: Body::Parked(String::new()), file: Some(file), dirty: false, draft_stale: false };
            self.push_doc(doc, window, cx);
            return;
        }
=======
>>>>>>> origin/feat/native-shell
        match read_file(&path, None) {
            Ok(loaded) => {
                session::remember(&mut self.recent, &path);
                self.rebuild_menus(cx);
                let doc = Doc {
                    id: session::new_id(),
                    name: session::file_name(&path),
                    body: Body::Parked(loaded.text),
                    file: Some(OnDisk {
                        path,
                        encoding: loaded.encoding,
                        bom: loaded.bom,
                        eol: loaded.eol,
                        stamp: Some(loaded.stamp),
                    }),
                    dirty: false,
                    draft_stale: false,
                };
                self.push_doc(doc, window, cx);
            }
            Err(error) => {
                self.status = format!("Öffnen fehlgeschlagen: {error}").into();
                cx.notify();
            }
        }
    }

    fn open(&mut self, _: &Open, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt: None });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(picked))) = paths.await {
                this.update_in(cx, |this, window, cx| {
                    for path in picked {
                        this.open_path(path, window, cx);
                    }
                })
                .ok();
            }
        })
        .detach();
    }

    fn open_recent(&mut self, action: &OpenRecent, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = self.recent.get(action.0).cloned() {
            self.open_path(PathBuf::from(path), window, cx);
        }
    }

    fn clear_recent(&mut self, _: &ClearRecent, _: &mut Window, cx: &mut Context<Self>) {
        self.recent.clear();
        self.rebuild_menus(cx);
        self.schedule_persist(cx);
    }

    fn reload(&mut self, _: &Reload, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.docs[self.active].file.as_ref().map(|f| f.path.clone()) else { return };
<<<<<<< HEAD
        if session::is_large_file(&path) {
            // The large-file view reads the file anew when it is built.
            let doc = &mut self.docs[self.active];
            doc.body = Body::Parked(String::new());
            doc.dirty = false;
            doc.draft_stale = false;
            self.activate(self.active, window, cx);
            return;
        }
=======
>>>>>>> origin/feat/native-shell
        match read_file(&path, None) {
            Ok(loaded) => {
                let doc = &mut self.docs[self.active];
                // shortcut: unsaved changes are replaced without asking; the
                // editor core (N4) brings the "file changed on disk" bar.
                doc.body = Body::Parked(loaded.text);
                doc.file = Some(OnDisk { path, encoding: loaded.encoding, bom: loaded.bom, eol: loaded.eol, stamp: Some(loaded.stamp) });
                doc.dirty = false;
                doc.draft_stale = false;
                self.activate(self.active, window, cx);
                self.schedule_persist(cx);
            }
            Err(error) => {
                self.status = format!("Neu laden fehlgeschlagen: {error}").into();
                cx.notify();
            }
        }
    }

    // ---- saving -----------------------------------------------------------

    /// Writes tab `ix` to its file. `false` when it has none or writing failed.
    fn save_doc(&mut self, ix: usize, cx: &mut Context<Self>) -> bool {
<<<<<<< HEAD
        if matches!(self.docs[ix].body, Body::Large(_)) {
            self.status = "Große Dateien werden nur gelesen, nicht gespeichert.".into();
            cx.notify();
            return false;
        }
=======
>>>>>>> origin/feat/native-shell
        let text = self.docs[ix].text(cx);
        let doc = &mut self.docs[ix];
        let Some(file) = doc.file.as_mut() else { return false };
        match write_file(&file.path, &text, &file.encoding, file.bom, file.eol, file.stamp, false) {
            Ok(stamp) => {
                file.stamp = Some(stamp);
                doc.dirty = false;
                doc.draft_stale = false;
                let path = file.path.clone();
                if let Some(store) = &self.store {
                    store.drop_draft(&doc.id).ok();
                }
                session::remember(&mut self.recent, &path);
                self.status = if AppSettings::get(cx).nyu.allows(NyuMoment::Saved) {
                    format!("Gespeichert · {}  ฅ^•ﻌ•^ฅ", path.display()).into()
                } else {
                    format!("Gespeichert · {}", path.display()).into()
                };
                self.rebuild_menus(cx);
                self.schedule_persist(cx);
                cx.notify();
                true
            }
            Err(error) => {
                self.status = format!("Speichern fehlgeschlagen: {error}").into();
                cx.notify();
                false
            }
        }
    }

    fn save(&mut self, _: &Save, window: &mut Window, cx: &mut Context<Self>) {
        if self.docs[self.active].file.is_some() {
            self.save_doc(self.active, cx);
        } else {
            self.save_as_then(self.active, false, window, cx);
        }
    }

    fn save_as(&mut self, _: &SaveAs, window: &mut Window, cx: &mut Context<Self>) {
        self.save_as_then(self.active, false, window, cx);
    }

    fn save_as_then(&mut self, ix: usize, close: bool, window: &mut Window, cx: &mut Context<Self>) {
        let doc = &self.docs[ix];
        let id = doc.id.clone();
        let directory = doc
            .file
            .as_ref()
            .and_then(|f| f.path.parent().map(|p| p.to_path_buf()))
            .or_else(dirs::document_dir)
            .or_else(dirs::home_dir)
            .unwrap_or_default();
        let suggested = if doc.file.is_some() { doc.name.clone() } else { format!("{}.txt", doc.name) };
        let picked = cx.prompt_for_new_path(&directory, Some(&suggested));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = picked.await else { return };
            this.update_in(cx, |this, window, cx| {
                let Some(ix) = this.docs.iter().position(|d| d.id == id) else { return };
                let doc = &mut this.docs[ix];
                // The encoding and line endings stay; only the place changes.
                let mut file = doc.file.clone().unwrap_or_else(|| OnDisk::new_file(path.clone()));
                file.path = path.clone();
                file.stamp = None;
                doc.file = Some(file);
                doc.name = session::file_name(&path);
                if this.save_doc(ix, cx) && close {
                    this.remove_doc(ix, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn save_all(&mut self, _: &SaveAll, _: &mut Window, cx: &mut Context<Self>) {
        // Untitled notes stay as they are: they survive as drafts anyway, and a
        // row of "Save as" dialogs is not what anyone wants from this.
        for ix in 0..self.docs.len() {
            if self.docs[ix].dirty && self.docs[ix].file.is_some() {
                self.save_doc(ix, cx);
            }
        }
    }

    // ---- closing ----------------------------------------------------------

    fn close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        self.close(self.active, window, cx);
    }

    fn close(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get(ix) else { return };
        if !doc.dirty || !AppSettings::get(cx).confirm_close {
            self.remove_doc(ix, window, cx);
            return;
        }
        let id = doc.id.clone();
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("Änderungen an „{}“ speichern?", doc.name),
            Some("Ohne Speichern landet der Text im Papierkorb und lässt sich mit „Geschlossenen Tab wiederherstellen“ zurückholen."),
            &["Speichern", "Nicht speichern", "Abbrechen"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let Ok(answer) = answer.await else { return };
            this.update_in(cx, |this, window, cx| {
                let Some(ix) = this.docs.iter().position(|d| d.id == id) else { return };
                match answer {
                    0 if this.docs[ix].file.is_some() => {
                        if this.save_doc(ix, cx) {
                            this.remove_doc(ix, window, cx);
                        }
                    }
                    0 => this.save_as_then(ix, true, window, cx),
                    1 => this.remove_doc(ix, window, cx),
                    _ => {}
                }
            })
            .ok();
        })
        .detach();
    }

    /// Closes tab `ix` without asking; unsaved text goes to the trash first.
    fn remove_doc(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if ix >= self.docs.len() {
            return;
        }
        let text = self.docs[ix].text(cx);
        let doc = self.docs.remove(ix);
        if doc.dirty {
            let note = TrashNote {
                name: doc.name.clone(),
                path: doc.file.as_ref().map(|f| f.path.to_string_lossy().into_owned()),
                text,
                encoding: doc.file.as_ref().map_or_else(|| "UTF-8".into(), |f| f.encoding.clone()),
                bom: doc.file.as_ref().is_some_and(|f| f.bom),
                eol: doc.file.as_ref().map_or_else(Default::default, |f| f.eol),
                language: None,
                extra: Default::default(),
            };
            match self.store.as_ref().map(|store| store.trash_note(note)) {
                Some(Ok(summary)) => self.closed.push(Closed::Trashed(summary.id)),
                Some(Err(error)) => {
                    // Keeping the tab is the only way not to lose the text.
                    self.status = format!("Schließen abgebrochen, Papierkorb nicht beschreibbar: {error}").into();
                    self.docs.insert(ix, doc);
                    cx.notify();
                    return;
                }
                None => {}
            }
        } else if let Some(file) = &doc.file {
            self.closed.push(Closed::File(file.path.clone()));
        }
        if self.docs.is_empty() {
            self.new_note(&NewNote, window, cx);
        } else {
            let next = if ix <= self.active { self.active.saturating_sub(1) } else { self.active };
            self.activate(next, window, cx);
        }
        self.schedule_persist(cx);
    }

    fn close_many(&mut self, keep: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let ids: Vec<String> = self.docs.iter().map(|d| d.id.clone()).filter(|id| Some(id) != keep.as_ref()).collect();
        for id in ids {
            if let Some(ix) = self.docs.iter().position(|d| d.id == id) {
                self.remove_doc(ix, window, cx);
            }
        }
    }

    fn close_all(&mut self, _: &CloseAll, window: &mut Window, cx: &mut Context<Self>) {
        self.close_many(None, window, cx);
    }

    fn close_others(&mut self, _: &CloseOthers, window: &mut Window, cx: &mut Context<Self>) {
        let keep = self.docs[self.active].id.clone();
        self.close_many(Some(keep), window, cx);
    }

    fn reopen_closed(&mut self, _: &ReopenClosed, window: &mut Window, cx: &mut Context<Self>) {
        let Some(closed) = self.closed.pop() else { return };
        match closed {
            Closed::File(path) => self.open_path(path, window, cx),
            Closed::Trashed(trash_id) => {
                let Some(store) = self.store.clone() else { return };
                let Ok(Some(entry)) = store.read_trash(&trash_id) else { return };
                let note = entry.note;
                let file = note.path.map(|path| OnDisk {
                    path: PathBuf::from(path),
                    encoding: note.encoding,
                    bom: note.bom,
                    eol: note.eol,
                    // Not read now: saving checks against nothing, like "Save as".
                    stamp: None,
                });
                let doc = Doc { id: session::new_id(), name: note.name, file, body: Body::Parked(note.text), dirty: true, draft_stale: true };
                self.push_doc(doc, window, cx);
                store.delete_trash(&trash_id).ok();
            }
        }
    }

    // ---- persisting -------------------------------------------------------

    fn schedule_persist(&mut self, cx: &mut Context<Self>) {
        if self.store.is_none() || self.persist_task.is_some() {
            return;
        }
        self.persist_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PERSIST_DELAY).await;
            this.update(cx, |this, cx| {
                this.persist_task = None;
                this.persist(cx);
            })
            .ok();
        }));
    }

    /// Parks every changed text and writes the session. Runs on the main thread:
    /// drafts are small, and a write that races the next keystroke is worse.
    pub fn persist(&mut self, cx: &mut Context<Self>) {
        let Some(store) = self.store.clone() else { return };
        for ix in 0..self.docs.len() {
            if self.docs[ix].dirty && self.docs[ix].draft_stale {
                let text = self.docs[ix].text(cx);
                match store.write_draft(&self.docs[ix].id, &text) {
                    Ok(()) => self.docs[ix].draft_stale = false,
                    Err(error) => eprintln!("uwunotes: draft not written: {error}"),
                }
            }
        }
        let active = self.docs.get(self.active).map_or("", |d| d.id.as_str());
        let (stored, drafts) = session::snapshot(
            self.docs.iter().map(|d| DocSnapshot { id: &d.id, name: &d.name, file: d.file.as_ref(), dirty: d.dirty }),
            active,
            &self.recent,
        );
        if let Err(error) = store.save(&stored) {
            eprintln!("uwunotes: session not saved: {error}");
            return;
        }
        store.prune_drafts(&drafts, self.prune_allowed).ok();
    }

    // ---- view, settings, menus ---------------------------------------------

    fn next_tab(&mut self, _: &NextTab, window: &mut Window, cx: &mut Context<Self>) {
        self.activate((self.active + 1) % self.docs.len(), window, cx);
    }

    fn previous_tab(&mut self, _: &PreviousTab, window: &mut Window, cx: &mut Context<Self>) {
        self.activate((self.active + self.docs.len() - 1) % self.docs.len(), window, cx);
    }

    fn apply_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = AppSettings::get(cx).clone();
        for doc in &self.docs {
<<<<<<< HEAD
            if let Body::Live(pane, _) = &doc.body {
                pane.read(cx).state.clone().update(cx, |editor, cx| {
=======
            if let Body::Live(editor, _) = &doc.body {
                editor.update(cx, |editor, cx| {
>>>>>>> origin/feat/native-shell
                    editor.set_soft_wrap(settings.soft_wrap, window, cx);
                    editor.set_line_number(settings.line_numbers, window, cx);
                });
            }
        }
        apply_appearance(window, cx);
        self.rebuild_menus(cx);
        cx.notify();
    }

    fn rebuild_menus(&mut self, cx: &mut Context<Self>) {
        cx.set_menus(crate::menus::build(AppSettings::get(cx), &self.recent));
        self.menu_bar.update(cx, |bar, cx| bar.reload(cx));
    }

    fn open_settings(&mut self, _: &OpenSettings, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(handle) = self.settings_window {
            if handle.update(cx, |_, window, _| window.activate_window()).is_ok() {
                return;
            }
        }
        let task = crate::settings_window::open(cx);
        cx.spawn(async move |this, cx| {
            if let Ok((handle, _)) = task.await {
                this.update(cx, |this, _| this.settings_window = Some(handle)).ok();
            }
        })
        .detach();
    }

    fn about(&mut self, _: &About, window: &mut Window, cx: &mut Context<Self>) {
        let detail = format!("Version {}\nNative Ausgabe (Vorschau)", env!("CARGO_PKG_VERSION"));
        let _ = window.prompt(PromptLevel::Info, "UwUNotes", Some(&detail), &["OK"], cx);
    }

    /// After the first frame with the file in it: report and quit.
    fn report_once(&mut self, window: &mut Window) {
        let Some((probe, main_ms)) = self.probe.take() else { return };
<<<<<<< HEAD
        window.on_next_frame(move |_, cx| {
            let memory = memory_stats::memory_stats().map_or(0, |m| m.physical_mem);
            let line = serde_json::json!({ "main": main_ms, "painted": crate::now_ms(), "memory": memory });
=======
        crate::probe_mark("render");
        window.on_next_frame(move |_, cx| {
            let memory = memory_stats::memory_stats().map_or(0, |m| m.physical_mem);
            let line = serde_json::json!({ "main": main_ms, "painted": crate::now_ms(), "memory": memory, "marks": crate::probe_marks() });
>>>>>>> origin/feat/native-shell
            let _ = std::fs::write(probe, format!("{line}\n"));
            cx.quit();
        });
    }

    fn render_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let tabs = self.docs.iter().enumerate().map(|(ix, doc)| {
            let label = if doc.dirty { format!("● {}", doc.name) } else { doc.name.clone() };
            let this = this.clone();
            Tab::new().label(label).suffix(
                Button::new(("close", ix))
                    .ghost()
                    .size(ButtonSize::Small)
                    .icon(Icon::Close)
                    .tooltip("Schließen")
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        this.update(cx, |this, cx| this.close(ix, window, cx)).ok();
                    }),
            )
        });
        TabBar::new("tabs")
            .selected_index(self.active)
            .on_click(cx.listener(|this, ix: &usize, window, cx| this.activate(*ix, window, cx)))
            .children(tabs)
            .suffix(
                Button::new("new-note")
                    .ghost()
                    .size(ButtonSize::Small)
                    .icon(Icon::Add)
                    .tooltip("Neu")
                    .on_click(cx.listener(|this, _, window, cx| this.new_note(&NewNote, window, cx))),
            )
    }

    fn status_line(&self) -> SharedString {
        if !self.status.is_empty() {
            return self.status.clone();
        }
        match self.docs.get(self.active).and_then(|d| d.file.as_ref()) {
            Some(file) => {
                let eol = match file.eol {
                    uwunotes_fs::Eol::Crlf => "CRLF",
                    uwunotes_fs::Eol::Cr => "CR",
                    uwunotes_fs::Eol::Lf => "LF",
                };
                format!("{} · {}{} · {eol}", file.path.display(), file.encoding, if file.bom { " mit BOM" } else { "" }).into()
            }
            None => "Notiz, noch nicht gespeichert · bleibt auch nach dem Schließen erhalten".into(),
        }
    }
}

/// Light, dark or whatever the system is in, as the settings say.
pub fn apply_appearance(window: &mut Window, cx: &mut App) {
    // Not `uwu_gpui::follow_system_appearance`: that one always follows the
    // system, and the settings may say otherwise.
    let dark = match AppSettings::get(cx).appearance {
        Appearance::Light => false,
        Appearance::Dark => true,
        Appearance::System => matches!(window.appearance(), WindowAppearance::Dark | WindowAppearance::VibrantDark),
    };
    let current = *cx.uwu();
    if current.dark != dark {
        UwuTheme::new(dark, current.high_contrast).apply(cx);
    }
}

impl Render for Notes {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.report_once(window);
        let doc = &self.docs[self.active];
        let title = format!("{}{} – UwUNotes", if doc.dirty { "● " } else { "" }, doc.name);
        if title != self.title {
            window.set_window_title(&title);
            self.title = title;
        }
<<<<<<< HEAD
        let body: Option<AnyView> = match &doc.body {
            Body::Live(pane, _) => Some(pane.clone().into()),
            Body::Large(view) => Some(view.clone().into()),
=======
        let editor = match &doc.body {
            Body::Live(editor, _) => Some(editor.clone()),
>>>>>>> origin/feat/native-shell
            Body::Parked(_) => None,
        };
        let theme = cx.theme();
        let (background, foreground) = (theme.background, theme.foreground);
        let status = self.status_line();
        v_flex()
            .size_full()
            .bg(background)
            .text_color(foreground)
            .on_action(cx.listener(Self::new_note))
            .on_action(cx.listener(Self::open))
            .on_action(cx.listener(Self::open_recent))
            .on_action(cx.listener(Self::clear_recent))
            .on_action(cx.listener(Self::reload))
            .on_action(cx.listener(Self::save))
            .on_action(cx.listener(Self::save_as))
            .on_action(cx.listener(Self::save_all))
            .on_action(cx.listener(Self::close_tab))
            .on_action(cx.listener(Self::close_all))
            .on_action(cx.listener(Self::close_others))
            .on_action(cx.listener(Self::reopen_closed))
            .on_action(cx.listener(Self::next_tab))
            .on_action(cx.listener(Self::previous_tab))
            .on_action(cx.listener(Self::open_settings))
            .on_action(cx.listener(Self::about))
            .child(self.menu_bar.clone())
            .child(self.render_tabs(cx))
<<<<<<< HEAD
            .child(div().flex_1().min_h_0().children(body))
=======
            .child(div().flex_1().min_h_0().children(editor.map(|editor| Editor::new(&editor).h_full().bordered(false))))
>>>>>>> origin/feat/native-shell
            .child(StatusBar::new().start(status))
    }
}
