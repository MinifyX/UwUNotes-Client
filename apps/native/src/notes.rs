//! The main window: tabs, the editor of the active tab, the status line.
//!
//! Nothing typed is ever lost. Every change marks its tab and, a moment later,
//! parks the text as a draft and writes the session; closing the window or a
//! crash therefore costs nothing, and the window comes back as it was. A tab
//! closed with unsaved changes goes to the session's trash and can be brought
//! back with "Geschlossenen Tab wiederherstellen".

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::input::{EditorState, InputEvent};
use gpui_kit::component::menu::AppMenuBar;
use gpui_kit::component::highlighter::HighlightTheme;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, GlobalState, Theme, TitleBar};
use uwu_gpui::{nyu, Button, Nyu, NyuCheer, NyuPose, NyuEmpty, NyuScene, ButtonSize, Icon, UwuTheme, UwuThemeExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use uwunotes_editor::view::{EditorPane, LargeView};
use uwunotes_fs::{read_file, write_file, LargeFile};
use uwunotes_session::{SessionStore, TrashNote};

use crate::menus::*;
use crate::session::{self, DocSnapshot, OnDisk, RemoteOrigin, Restored};
use crate::settings::{AppSettings, Appearance};

/// How long after the last keystroke the draft and the session are written.
const PERSIST_DELAY: Duration = Duration::from_millis(700);

pub(crate) enum Body {
    /// Restored but never shown: no editor yet, which keeps a start with
    /// dozens of notes as fast as a start with one.
    Parked(String),
    Live(Entity<EditorPane>, Subscription),
    /// Too big for the editor: shown read-only a screen at a time. Never
    /// dirty, so it is never saved, parked as a draft or trashed.
    Large(Entity<LargeView>),
}

pub(crate) struct Doc {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) file: Option<OnDisk>,
    pub(crate) body: Body,
    pub(crate) dirty: bool,
    /// The find bar's marks in this tab's editor, made the first time.
    pub(crate) marks: Option<crate::search_ui::Marks>,
    /// Changed since the last draft was written.
    pub(crate) draft_stale: bool,
    /// A file on a server (`remote_ui`); `file` is `None` then.
    pub(crate) remote: Option<RemoteOrigin>,
}

impl Doc {
    pub(crate) fn text(&self, cx: &App) -> String {
        match &self.body {
            Body::Parked(text) => text.clone(),
            Body::Live(pane, _) => pane.read(cx).state.read(cx).value().to_string(),
            Body::Large(_) => String::new(),
        }
    }

    fn is_blank(&self, cx: &App) -> bool {
        self.file.is_none() && self.remote.is_none() && !self.dirty && self.text(cx).is_empty()
    }
}

enum Closed {
    File(PathBuf),
    Trashed(String),
}

pub struct Notes {
    menu_bar: Entity<AppMenuBar>,
    pub(crate) docs: Vec<Doc>,
    pub(crate) active: usize,
    pub(crate) find: crate::search_ui::FindState,
    store: Option<Rc<SessionStore>>,
    /// Unclaimed drafts may be deleted: the restore read every one it named.
    prune_allowed: bool,
    recent: Vec<String>,
    closed: Vec<Closed>,
    pub(crate) status: SharedString,
    title: String,
    persist_task: Option<Task<()>>,
    settings_window: Option<AnyWindowHandle>,
    /// Keeps the active tab in view in a long row of notes.
    tab_scroll: ScrollHandle,
    /// Saves so far: each one gets its own short Nyu cheer.
    saves: usize,
    probe: Option<(PathBuf, f64)>,
    /// The Plugins menu's panels, windows and dictionaries; empty until used.
    pub(crate) plugins: crate::plugins::PluginState,
    window_handle: AnyWindowHandle,
    /// A newer version the feed offered, until it is installed.
    offer: Option<uwunotes_update::feed::Offer>,
    /// Datei › Von Server öffnen…; nothing in it until first used.
    pub(crate) remote: crate::remote_ui::RemoteState,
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
            find: crate::search_ui::FindState::new(window, cx),
            store: store.map(Rc::new),
            prune_allowed: restored.as_ref().is_none_or(|r| r.complete),
            recent: Vec::new(),
            closed: Vec::new(),
            status: SharedString::default(),
            title: String::new(),
            persist_task: None,
            settings_window: None,
            saves: 0,
            tab_scroll: ScrollHandle::new(),
            offer: None,
            remote: Default::default(),
            probe,
            plugins: Default::default(),
            window_handle: window.window_handle(),
            _subscriptions: subscriptions,
        };
        // Quietly, once per start; never during a startup measurement.
        if this.probe.is_none() {
            this.look_for_update(false, cx);
        }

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
                    marks: None,
                    remote: doc.remote,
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

    pub(crate) fn make_live(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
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
        let remote_path = doc.remote.as_ref().map(|r| PathBuf::from(&r.path));
        let language = uwunotes_editor::language_for(doc.file.as_ref().map(|f| f.path.as_path()).or(remote_path.as_deref()), false);
        let settings = AppSettings::get(cx).clone();
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .line_number(settings.line_numbers)
                .soft_wrap(settings.soft_wrap)
                // The find bar is ours: Strg+F and Strg+H come up to the window.
                .searchable(false)
                .language(language)
                .default_value(text)
        });
        let pane = cx.new(|_| EditorPane::from_state(editor.clone()));
        let id = doc.id.clone();
        let subscription = cx.subscribe_in(&editor, window, move |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                this.changed(&id, cx);
            }
        });
        doc.body = Body::Live(pane, subscription);
        crate::plugins::spell::apply(self, cx);
    }

    pub(crate) fn activate(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.docs.is_empty() {
            return;
        }
        self.active = ix.min(self.docs.len() - 1);
        self.tab_scroll.scroll_to_item(self.active);
        self.make_live(self.active, window, cx);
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
        }
        self.status = SharedString::default();
        if self.find.open {
            self.clear_marks(cx);
            self.refresh_matches(cx);
        }
        cx.notify();
    }

    pub(crate) fn push_doc(&mut self, doc: Doc, window: &mut Window, cx: &mut Context<Self>) {
        // Opening a file replaces the empty "neu 1" a fresh window starts with.
        if self.docs.len() == 1 && self.docs[0].is_blank(cx) {
            self.docs.clear();
        }
        self.docs.push(doc);
        self.activate(self.docs.len() - 1, window, cx);
        self.schedule_persist(cx);
    }

    pub(crate) fn changed(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(doc) = self.docs.iter_mut().find(|d| d.id == id) {
            doc.dirty = true;
            doc.draft_stale = true;
        }
        // The marks and the count follow the text.
        self.refresh_matches(cx);
        self.schedule_persist(cx);
        cx.notify();
    }

    fn new_note(&mut self, _: &NewNote, window: &mut Window, cx: &mut Context<Self>) {
        let name = session::untitled_name(self.docs.iter().map(|d| d.name.as_str()));
        self.docs.push(Doc { id: session::new_id(), name, file: None, body: Body::Parked(String::new()), dirty: false, draft_stale: false, marks: None, remote: None });
        self.activate(self.docs.len() - 1, window, cx);
        self.schedule_persist(cx);
    }

    pub fn open_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.docs.iter().position(|d| d.file.as_ref().is_some_and(|f| f.path == path)) {
            self.activate(ix, window, cx);
            return;
        }
        if session::is_large_file(&path) {
            session::remember(&mut self.recent, &path);
            self.rebuild_menus(cx);
            let file = OnDisk { path: path.clone(), encoding: "UTF-8".into(), bom: false, eol: Default::default(), stamp: None };
            let doc = Doc { id: session::new_id(), name: session::file_name(&path), body: Body::Parked(String::new()), file: Some(file), dirty: false, draft_stale: false, marks: None, remote: None };
            self.push_doc(doc, window, cx);
            return;
        }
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
                    marks: None,
                    remote: None,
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
        if self.docs[self.active].remote.is_some() {
            let id = self.docs[self.active].id.clone();
            return self.reload_remote(id, window, cx);
        }
        let Some(path) = self.docs[self.active].file.as_ref().map(|f| f.path.clone()) else { return };
        if session::is_large_file(&path) {
            // The large-file view reads the file anew when it is built.
            let doc = &mut self.docs[self.active];
            doc.body = Body::Parked(String::new());
            doc.dirty = false;
            doc.draft_stale = false;
            self.activate(self.active, window, cx);
            return;
        }
        match read_file(&path, None) {
            Ok(loaded) => {
                let doc = &mut self.docs[self.active];
                // shortcut: unsaved changes are replaced without asking; the
                // editor core (N4) brings the "file changed on disk" bar.
                doc.body = Body::Parked(loaded.text);
                doc.marks = None;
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
        if matches!(self.docs[ix].body, Body::Large(_)) {
            self.status = "Große Dateien werden nur gelesen, nicht gespeichert.".into();
            cx.notify();
            return false;
        }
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
                self.status = format!("Gespeichert · {}", path.display()).into();
                self.cheer_saved(cx);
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

    /// Each save gets its own short Nyu cheer.
    pub(crate) fn cheer_saved(&mut self, cx: &mut Context<Self>) {
        self.saves += 1;
        cx.notify();
    }

    fn save(&mut self, _: &Save, window: &mut Window, cx: &mut Context<Self>) {
        if self.docs[self.active].remote.is_some() {
            let id = self.docs[self.active].id.clone();
            self.save_remote(id, false, window, cx);
        } else if self.docs[self.active].file.is_some() {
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
        let suggested = if doc.file.is_some() || doc.remote.is_some() { doc.name.clone() } else { format!("{}.txt", doc.name) };
        let picked = cx.prompt_for_new_path(&directory, Some(&suggested));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = picked.await else { return };
            this.update_in(cx, |this, window, cx| {
                let Some(ix) = this.docs.iter().position(|d| d.id == id) else { return };
                let doc = &mut this.docs[ix];
                // The encoding and line endings stay; only the place changes.
                let mut file = doc.file.clone().unwrap_or_else(|| match &doc.remote {
                    Some(r) => OnDisk { path: path.clone(), encoding: r.encoding.clone(), bom: r.bom, eol: r.eol, stamp: None },
                    None => OnDisk::new_file(path.clone()),
                });
                file.path = path.clone();
                file.stamp = None;
                doc.file = Some(file);
                // A server file saved here becomes this local file.
                doc.remote = None;
                doc.name = session::file_name(&path);
                if this.save_doc(ix, cx) && close {
                    this.remove_doc(ix, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn save_all(&mut self, _: &SaveAll, window: &mut Window, cx: &mut Context<Self>) {
        // Untitled notes stay as they are: they survive as drafts anyway, and a
        // row of "Save as" dialogs is not what anyone wants from this.
        for ix in 0..self.docs.len() {
            if self.docs[ix].dirty && self.docs[ix].file.is_some() {
                self.save_doc(ix, cx);
            } else if self.docs[ix].dirty && self.docs[ix].remote.is_some() {
                let id = self.docs[ix].id.clone();
                self.save_remote(id, false, window, cx);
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
                    0 if this.docs[ix].remote.is_some() => this.save_remote(id.clone(), true, window, cx),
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
    pub(crate) fn remove_doc(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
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
                let doc = Doc { id: session::new_id(), name: note.name, file, body: Body::Parked(note.text), dirty: true, draft_stale: true, marks: None, remote: None };
                self.push_doc(doc, window, cx);
                store.delete_trash(&trash_id).ok();
            }
        }
    }

    // ---- persisting -------------------------------------------------------

    pub(crate) fn schedule_persist(&mut self, cx: &mut Context<Self>) {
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
            // A server tab keeps a draft even when saved: a restart brings it
            // back without connecting.
            if (self.docs[ix].dirty || self.docs[ix].remote.is_some()) && self.docs[ix].draft_stale {
                let text = self.docs[ix].text(cx);
                match store.write_draft(&self.docs[ix].id, &text) {
                    Ok(()) => self.docs[ix].draft_stale = false,
                    Err(error) => eprintln!("uwunotes: draft not written: {error}"),
                }
            }
        }
        let active = self.docs.get(self.active).map_or("", |d| d.id.as_str());
        let (stored, drafts) = session::snapshot(
            self.docs.iter().map(|d| DocSnapshot { id: &d.id, name: &d.name, file: d.file.as_ref(), remote: d.remote.as_ref(), dirty: d.dirty }),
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
            if let Body::Live(pane, _) = &doc.body {
                pane.read(cx).state.clone().update(cx, |editor, cx| {
                    editor.set_soft_wrap(settings.soft_wrap, window, cx);
                    editor.set_line_number(settings.line_numbers, window, cx);
                });
            }
        }
        apply_appearance(window, cx);
        nyu::set_mode(settings.nyu.to_uwu(), cx);
        crate::plugins::spell::apply(self, cx);
        self.rebuild_menus(cx);
        cx.notify();
    }

    fn rebuild_menus(&mut self, cx: &mut Context<Self>) {
        let build = |cx: &App| crate::menus::build(AppSettings::get(cx), &self.recent);
        // The in-window bar (Windows, Linux) draws from the kit's own copy, not
        // from `set_menus`: without this it stays empty. `Menu` is not `Clone`.
        let owned = build(cx).into_iter().map(Menu::owned).collect();
        GlobalState::global_mut(cx).set_app_menus(owned);
        let menus = build(cx);
        cx.set_menus(menus);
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

    /// Asks the feed in the background. `asked`: the user chose the menu item,
    /// so "up to date" and failures are said too, not only an offer.
    fn look_for_update(&mut self, asked: bool, cx: &mut Context<Self>) {
        let task = cx.background_spawn(async { crate::update::check() });
        cx.spawn(async move |this, cx| {
            let found = task.await;
            this.update(cx, |this, cx| {
                match found {
                    Ok(Some(offer)) => {
                        this.status = format!("UwUNotes {} ist da · Hilfe › Update installieren", offer.version).into();
                        this.offer = Some(offer);
                    }
                    Ok(None) if asked => this.status = "UwUNotes ist aktuell".into(),
                    Err(error) if asked => this.status = format!("Keine Antwort vom Update-Server: {error}").into(),
                    _ => return,
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn check_updates(&mut self, _: &CheckUpdates, _: &mut Window, cx: &mut Context<Self>) {
        self.status = "Suche nach Updates…".into();
        cx.notify();
        self.look_for_update(true, cx);
    }

    fn install_update(&mut self, _: &InstallUpdate, window: &mut Window, cx: &mut Context<Self>) {
        let Some(offer) = self.offer.clone() else {
            return self.check_updates(&CheckUpdates, window, cx);
        };
        // Every tab is on disk before anything replaces this program.
        self.persist(cx);
        self.status = format!("Lade UwUNotes {} …", offer.version).into();
        cx.notify();
        let task = cx.background_spawn(async move { crate::update::install(&offer) });
        cx.spawn(async move |this, cx| match task.await {
            // The setup or the new copy takes over once this one is gone.
            Ok(()) => cx.update(|cx| cx.quit()),
            Err(error) => {
                this.update(cx, |this, cx| {
                    this.status = format!("Update fehlgeschlagen: {error}").into();
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    /// After the first frame with the file in it: report and quit.
    fn report_once(&mut self, window: &mut Window) {
        let Some((probe, main_ms)) = self.probe.take() else { return };
        crate::probe_mark("render");
        window.on_next_frame(move |_, cx| {
            let memory = memory_stats::memory_stats().map_or(0, |m| m.physical_mem);
            let line = serde_json::json!({ "main": main_ms, "painted": crate::now_ms(), "memory": memory, "marks": crate::probe_marks() });
            let _ = std::fs::write(probe, format!("{line}\n"));
            cx.quit();
        });
    }

    /// The tab row as the Tauri version drew it: editor tabs side by side,
    /// split by hairlines, the active one on the editor's ground with a pink
    /// line on top; a dot for unsaved changes, the cross on hover.
    fn render_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let c = cx.uwu().colors;
        let deep = cx
            .theme()
            .highlight_theme
            .style
            .editor_background
            .unwrap_or(c.canvas.into());
        let modified = cx.theme().highlight_theme.style.status.modified(cx);
        let tabs = self.docs.iter().enumerate().map(|(ix, doc)| {
            let active = ix == self.active;
            let group: SharedString = format!("tab-{ix}").into();
            let close = div()
                .id(("tab-close", ix))
                .flex_none()
                .size(u(20.))
                .mr(u(6.))
                .rounded(u(4.))
                .flex()
                .items_center()
                .justify_center()
                .hover(|s| s.bg(c.elevated))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.close(ix, window, cx);
                }))
                .child(
                    div()
                        .when(doc.dirty || !active, |d| d.invisible())
                        .group_hover(group.clone(), |s| s.visible())
                        .child(Icon::Close.el(c.muted)),
                )
                .when(doc.dirty, |d| {
                    d.child(
                        div()
                            .absolute()
                            .size(u(7.))
                            .rounded_full()
                            .bg(modified)
                            .group_hover(group.clone(), |s| s.invisible()),
                    )
                });
            div()
                .id(("tab", ix))
                .group(group)
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .max_w(u(220.))
                .h_full()
                .border_r_1()
                .border_color(c.hairline)
                .text_size(u(14.))
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .map(|tab| {
                    if active {
                        tab.bg(deep).text_color(c.ink).child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .right_0()
                                .h(u(2.))
                                .bg(c.pink),
                        )
                    } else {
                        tab.text_color(c.muted).hover(|s| s.bg(c.elevated))
                    }
                })
                .on_click(cx.listener(move |this, _, window, cx| this.activate(ix, window, cx)))
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |this, _, window, cx| this.close(ix, window, cx)),
                )
                .child(
                    div()
                        .pl(u(12.))
                        .pr(u(4.))
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(doc.name.clone()),
                )
                .child(close)
        });
        h_flex()
            .w_full()
            .h(u(38.))
            .flex_none()
            .pr(u(4.))
            .bg(c.surface)
            .border_b_1()
            .border_color(c.hairline)
            .child(
                div()
                    .id("tabs")
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_x_scroll()
                    .track_scroll(&self.tab_scroll)
                    .children(tabs),
            )
            .child(
                Button::new("new-note")
                    .ghost()
                    .size(ButtonSize::Small)
                    .icon(Icon::Add)
                    .tooltip("Neu")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.new_note(&NewNote, window, cx)),
                    ),
            )
    }

    /// Off the Mac the window draws its own title bar, like the Tauri
    /// version: the UwUNotes mark and name on the suite's surface, the
    /// window buttons on the right. macOS keeps its own.
    fn render_title_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if cfg!(target_os = "macos") {
            return None;
        }
        let c = cx.uwu().colors;
        let mark = Arc::new(Image::from_bytes(
            ImageFormat::Svg,
            include_bytes!("../../../brand/uwunotes-symbol.svg").to_vec(),
        ));
        Some(
            TitleBar::new()
                .h(u(38.))
                .bg(c.surface)
                .border_color(c.surface)
                .child(
                    h_flex()
                        .gap(u(8.))
                        .items_center()
                        .child(img(mark).size(u(24.)))
                        .child(
                            h_flex()
                                .text_size(u(16.))
                                .font_weight(FontWeight::BOLD)
                                .child(div().text_color(c.pink).child("UwU"))
                                .child(div().text_color(c.ink).child("Notes")),
                        ),
                )
                .into_any_element(),
        )
    }

    /// The tool row under the menus, as in the Tauri version.
    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let c = cx.uwu().colors;
        // Icon buttons sized like UwUMail's rail: 20 px icons on 34 px targets.
        let tool = |id: &'static str, icon: Icon, label: &'static str| {
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(SharedString::from(label))
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(u(34.))
                .rounded(u(8.))
                .cursor_pointer()
                .hover(|s| s.bg(c.elevated))
                .tooltip(uwu_gpui::Tooltip::builder(label.into()))
                .child(svg().path(icon.path()).size(u(20.)).text_color(c.ink))
        };
        let separator = || div().w(u(1.)).h(u(22.)).mx(u(6.)).bg(c.hairline);
        h_flex()
            .flex_none()
            .h(u(44.))
            .px(u(8.))
            .gap(u(2.))
            .items_center()
            .bg(c.surface)
            .border_t_1()
            .border_b_1()
            .border_color(c.hairline)
            .child(
                tool("tool-new", Icon::NewFile, "Neu")
                    .on_click(cx.listener(|this, _, w, cx| this.new_note(&NewNote, w, cx))),
            )
            .child(
                tool("tool-open", Icon::FolderOpen, "Öffnen…")
                    .on_click(cx.listener(|this, _, w, cx| this.open(&Open, w, cx))),
            )
            .child(
                tool("tool-save", Icon::Save, "Speichern")
                    .on_click(cx.listener(|this, _, w, cx| this.save(&Save, w, cx))),
            )
            .child(
                tool("tool-save-all", Icon::SaveAll, "Alle speichern")
                    .on_click(cx.listener(|this, _, w, cx| this.save_all(&SaveAll, w, cx))),
            )
            .child(
                tool("tool-close", Icon::CloseFile, "Schließen")
                    .on_click(cx.listener(|this, _, w, cx| this.close_tab(&CloseTab, w, cx))),
            )
            .child(
                tool("tool-close-all", Icon::CloseAll, "Alle schließen")
                    .on_click(cx.listener(|this, _, w, cx| this.close_all(&CloseAll, w, cx))),
            )
            .child(separator())
            .child(
                tool("tool-find", Icon::Search, "Suchen…")
                    .on_click(cx.listener(|this, _, w, cx| this.find(&Find, w, cx))),
            )
            .child(
                tool("tool-replace", Icon::Replace, "Ersetzen…")
                    .on_click(cx.listener(|this, _, w, cx| this.find_replace(&FindReplace, w, cx))),
            )
    }

    /// What the status bar says: the message or where the text lives on the
    /// left, encoding and line ends on the right, as in the Tauri version.
    fn status_line(&self) -> (SharedString, Option<SharedString>) {
        let eol_name = |eol: &uwunotes_fs::Eol| match eol {
            uwunotes_fs::Eol::Crlf => "CRLF",
            uwunotes_fs::Eol::Cr => "CR",
            uwunotes_fs::Eol::Lf => "LF",
        };
        let doc = self.docs.get(self.active);
        let (place, end) = if let Some(remote) = doc.and_then(|d| d.remote.as_ref()) {
            let root = if remote.sudo { " · als root" } else { "" };
            (
                format!("{}:{}{root}", remote.host_name, remote.path),
                Some(format!(
                    "{}{} · {}",
                    remote.encoding,
                    if remote.bom { " mit BOM" } else { "" },
                    eol_name(&remote.eol)
                )),
            )
        } else if let Some(file) = doc.and_then(|d| d.file.as_ref()) {
            (
                file.path.display().to_string(),
                Some(format!(
                    "{}{} · {}",
                    file.encoding,
                    if file.bom { " mit BOM" } else { "" },
                    eol_name(&file.eol)
                )),
            )
        } else {
            (
                "Notiz, noch nicht gespeichert · bleibt auch nach dem Schließen erhalten"
                    .to_owned(),
                None,
            )
        };
        let start = if self.status.is_empty() {
            place.into()
        } else {
            self.status.clone()
        };
        (start, end.map(Into::into))
    }
}

/// The editor's zoom in percent: Ctrl+wheel, Ctrl+Plus/Minus/0. A magnifying
/// glass, not a setting, as in the Tauri version: kept for the run, never saved.
#[derive(Clone, Copy)]
pub struct EditorZoom(pub u32);

impl Global for EditorZoom {}

/// The UI's rem at 100 % UI size, sized against UwUMail (menus 14 px, icons 20 px);
/// Ansicht › Oberflächengröße scales it.
const BASE_FONT: f32 = 16.;
/// Editor text at 100 % UI size and 100 % zoom.
const EDITOR_FONT: f32 = 15.;

/// The UI size from the settings, as a factor (1.25 = 125 %).
pub fn ui_scale(cx: &App) -> f32 {
    AppSettings::get(cx).ui_scale as f32 / 100.
}

/// A length of the window's own chrome in px at 100 %, scaled with the UI size
/// (rems follow the rem the UI size sets).
fn u(at_100: f32) -> Rems {
    rems(at_100 / BASE_FONT)
}
const ZOOM_STEPS: [u32; 14] = [50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300, 400];

/// The next step up (`up`) or down from the current zoom, even off the grid.
pub fn zoom_step(current: u32, up: bool) -> u32 {
    let next = if up {
        ZOOM_STEPS.iter().copied().find(|&s| s > current)
    } else {
        ZOOM_STEPS.iter().rev().copied().find(|&s| s < current)
    };
    next.unwrap_or(current)
}

pub fn set_zoom(zoom: u32, cx: &mut App) {
    cx.set_global(EditorZoom(zoom));
    apply_sizes(cx);
    cx.refresh_windows();
}

/// UI and editor sizes; theme changes reset them, so after every one.
fn apply_sizes(cx: &mut App) {
    let zoom = cx.try_global::<EditorZoom>().map_or(100, |z| z.0);
    let scale = ui_scale(cx);
    let theme = Theme::global_mut(cx);
    theme.font_size = px(BASE_FONT * scale);
    theme.mono_font_size = px(EDITOR_FONT * scale * zoom as f32 / 100.);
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
    // The UwU theme set has no syntax section, so the editor gets the old
    // UwUNotes code colours (code_theme.json, made from the Tauri app's
    // code.css): the deep ground, its gutter, pink caret and keywords.
    apply_sizes(cx);
    let code = CodeTheme::get(dark, current.high_contrast);
    let theme = Theme::global_mut(cx);
    // Theme changes reset all three, so compare all three.
    if *theme.highlight_theme != code.highlight
        || theme.caret != code.caret
        || theme.selection != code.selection
    {
        theme.highlight_theme = std::sync::Arc::new(code.highlight);
        theme.caret = code.caret;
        theme.selection = code.selection;
        cx.refresh_windows();
    }
}

/// One of the four editor colour sets in `code_theme.json`.
#[derive(serde::Deserialize)]
struct CodeTheme {
    #[serde(flatten)]
    highlight: HighlightTheme,
    caret: Hsla,
    selection: Hsla,
}

impl CodeTheme {
    fn get(dark: bool, high_contrast: bool) -> Self {
        let key = match (dark, high_contrast) {
            (false, false) => "light",
            (true, false) => "dark",
            (false, true) => "hl",
            (true, true) => "hd",
        };
        let mut all: std::collections::HashMap<String, CodeTheme> =
            serde_json::from_str(include_str!("code_theme.json"))
                .expect("code_theme.json is valid");
        all.remove(key).expect("code_theme.json has all four sets")
    }
}

/// What the plugins may see of the window (`plugins/`).
impl Notes {
    fn editor_in(doc: &Doc, cx: &App) -> Option<Entity<EditorState>> {
        match &doc.body {
            Body::Live(pane, _) => Some(pane.read(cx).state.clone()),
            Body::Parked(_) | Body::Large(_) => None,
        }
    }

    pub(crate) fn active_editor(&self, cx: &App) -> Option<Entity<EditorState>> {
        Self::editor_in(self.docs.get(self.active)?, cx)
    }

    pub(crate) fn active_doc_id(&self) -> Option<String> {
        self.docs.get(self.active).map(|d| d.id.clone())
    }

    pub(crate) fn active_file(&self) -> Option<&OnDisk> {
        self.docs.get(self.active)?.file.as_ref()
    }

    pub(crate) fn doc_name(&self, id: &str) -> Option<String> {
        self.docs.iter().find(|d| d.id == id).map(|d| d.name.clone())
    }

    pub(crate) fn editor_of(&self, id: &str, cx: &App) -> Option<Entity<EditorState>> {
        Self::editor_in(self.docs.iter().find(|d| d.id == id)?, cx)
    }

    /// Every tab that has an editor: id, editor, file.
    pub(crate) fn live_editors(&self, cx: &App) -> Vec<(String, Entity<EditorState>, Option<PathBuf>)> {
        self.docs
            .iter()
            .filter_map(|d| Some((d.id.clone(), Self::editor_in(d, cx)?, d.file.as_ref().map(|f| f.path.clone()))))
            .collect()
    }

    pub(crate) fn window_handle(&self) -> Option<AnyWindowHandle> {
        Some(self.window_handle)
    }

    pub(crate) fn set_status(&mut self, status: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.status = status.into();
        cx.notify();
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
        // Nyu sleeps on an empty note, in the corner, never over the text.
        // An untitled note nobody has typed in yet is empty by definition.
        let empty = doc.file.is_none() && doc.remote.is_none() && !doc.dirty;
        let body: Option<AnyView> = match &doc.body {
            Body::Live(pane, _) => Some(pane.clone().into()),
            Body::Large(view) => Some(view.clone().into()),
            Body::Parked(_) => None,
        };
        let theme = cx.theme();
        let (background, foreground) = (theme.background, theme.foreground);
        let (status, status_end) = self.status_line();
        let muted = cx.uwu().colors.muted;
        let title_bar = self.render_title_bar(cx);
        let toolbar = self.render_toolbar(cx);
        let find_bar = self.find.open.then(|| self.render_find_bar(cx).into_any_element());
        let results = self.render_results(cx).map(|r| r.into_any_element());
        let panels = crate::plugins::panels(&self.plugins, cx);
        let remote = self.render_remote(cx);
        let root = v_flex()
            .size_full()
            .bg(background)
            .text_color(foreground)
            .on_action(cx.listener(Self::new_note))
            .on_action(cx.listener(Self::open))
            .on_action(cx.listener(Self::open_remote))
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
            .on_action(cx.listener(Self::find))
            .on_action(cx.listener(Self::find_replace))
            .on_action(cx.listener(Self::find_in_files_open))
            .on_action(cx.listener(Self::editor_search))
            .on_action(cx.listener(Self::editor_replace))
            .on_action(cx.listener(Self::find_next))
            .on_action(cx.listener(Self::find_previous))
            .on_action(cx.listener(Self::select_all_matches))
            .on_action(cx.listener(Self::find_all_current))
            .on_action(cx.listener(Self::find_all_open))
            .on_action(cx.listener(Self::find_in_files))
            .on_action(cx.listener(Self::replace_next))
            .on_action(cx.listener(Self::replace_all))
            .on_action(cx.listener(Self::replace_all_open))
            .on_action(cx.listener(Self::stop_search))
            .on_action(cx.listener(Self::toggle_results))
            .on_action(cx.listener(Self::next_result))
            .on_action(cx.listener(Self::previous_result))
            .on_action(cx.listener(Self::check_updates))
            .on_action(cx.listener(Self::install_update));
        // Ctrl+wheel zooms, caught before the editor would scroll with it.
        let wheel = canvas(
            |_, _, _| {},
            |_, _, window, _| {
                window.on_mouse_event(|event: &ScrollEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture || !event.modifiers.secondary(cx) {
                        return;
                    }
                    let dy = event.delta.pixel_delta(px(16.)).y;
                    if dy == px(0.) {
                        return;
                    }
                    cx.stop_propagation();
                    let current = cx.try_global::<EditorZoom>().map_or(100, |z| z.0);
                    set_zoom(zoom_step(current, dy > px(0.)), cx);
                });
            },
        )
        .absolute()
        .size_full();
        crate::plugins::register(root.relative().child(wheel), cx)
            // The kit's menu bar is size_full at its root: without a fixed row
            // it takes the whole window.
            .children(title_bar)
            .child(div().flex_none().h(u(32.)).px(u(6.)).bg(cx.uwu().colors.surface).child(self.menu_bar.clone()))
            .child(toolbar)
            .child(self.render_tabs(cx))
            .children(find_bar)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .children(body)
                    .when(empty, |area| {
                        area.child(
                            div()
                                .absolute()
                                .bottom_4()
                                .right_4()
                                .child(NyuEmpty::new(NyuScene::EmptyTab, "Leere Notiz").text("Einfach lostippen, gespeichert wird von selbst.")),
                        )
                    }),
            )
            .children(results)
            .children(remote)
            .children(panels)
            .child(
                // The status bar as in the Tauri version, a little taller so Nyu fits inside it.
                h_flex()
                    .flex_none()
                    .h(u(32.))
                    .pl(u(6.))
                    .pr(u(12.))
                    .gap(u(16.))
                    .items_center()
                    .justify_between()
                    .bg(cx.uwu().colors.surface)
                    .border_t_1()
                    .border_color(cx.uwu().colors.hairline)
                    .text_size(u(13.))
                    .text_color(muted)
                    .child(
                        h_flex()
                            .gap(u(8.))
                            .items_center()
                            .min_w_0()
                            .child(div().flex_none().child(Nyu::pose(NyuPose::Froh).size(28. * ui_scale(cx))))
                            .child(div().overflow_hidden().text_ellipsis().whitespace_nowrap().child(status)),
                    )
                    .child(
                        h_flex()
                            .flex_none()
                            .gap(u(12.))
                            .items_center()
                            .when(self.saves > 0, |end| end.child(NyuCheer::new(("saved", self.saves))))
                            .children(status_end),
                    ),
            )
    }
}

#[cfg(test)]
mod zoom_tests {
    use super::zoom_step;

    #[test]
    fn steps_along_the_grid_and_stops_at_the_ends() {
        assert_eq!(zoom_step(100, true), 110);
        assert_eq!(zoom_step(100, false), 90);
        assert_eq!(zoom_step(105, false), 100);
        assert_eq!(zoom_step(400, true), 400);
        assert_eq!(zoom_step(50, false), 50);
    }
}
