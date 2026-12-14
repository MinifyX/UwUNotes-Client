//! Where the app keeps its things, and turning a stored session back into tabs.
//!
//! Every tab survives a restart and a crash: unsaved text is parked as a draft
//! by `uwunotes-session` a moment after each change. This module only decides
//! what a stored session means for the native window; the store itself stays
//! the one the Tauri version uses.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use uwunotes_fs::{read_file, Eol, FileStamp};
use uwunotes_session::{SessionDocument, SessionPane, SessionStore, StoredSession, SESSION_VERSION};

/// The one pane the native window has so far. Splits come later.
pub const PANE: &str = "main";

/// `…/app.uwunotes.native` in the system's data folder. Its own folder, not the
/// Tauri version's, so both can run side by side until the native one takes over.
pub fn data_directory() -> Option<PathBuf> {
    dirs::data_dir().map(|d| d.join("app.uwunotes.native"))
}

/// Where the Tauri version keeps its session (Tauri's `app_data_dir`).
pub fn tauri_directory() -> Option<PathBuf> {
    dirs::data_dir().map(|d| d.join("app.uwunotes.desktop"))
}

/// A file as it was read, so saving can put it back the same way.
#[derive(Clone, Debug)]
pub struct OnDisk {
    pub path: PathBuf,
    pub encoding: String,
    pub bom: bool,
    pub eol: Eol,
    /// `None` for a file this window has not read yet (a fresh "Save as").
    pub stamp: Option<FileStamp>,
}

impl OnDisk {
    pub fn new_file(path: PathBuf) -> Self {
        Self { path, encoding: "UTF-8".into(), bom: false, eol: Eol::default(), stamp: None }
    }
}

/// Where a tab on a server comes from (`remote_ui`). Kept in the session
/// document's `extra` as `remote`, in the Tauri version's shape, so its server
/// tabs come over too. Encoding, BOM and line endings travel in the document's
/// own fields.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteOrigin {
    pub host_id: uuid::Uuid,
    pub host_name: String,
    pub path: String,
    pub sudo: bool,
    /// What the tab last read or wrote; `None` saves without the check.
    pub stamp: Option<uwunotes_remote::RemoteStamp>,
    #[serde(skip)]
    pub encoding: String,
    #[serde(skip)]
    pub bom: bool,
    #[serde(skip)]
    pub eol: Eol,
}

impl RemoteOrigin {
    /// The file's name, for the tab.
    pub fn name(&self) -> String {
        self.path.rsplit('/').find(|part| !part.is_empty()).unwrap_or(&self.path).to_owned()
    }
}

/// One tab as the session gave it back.
#[derive(Debug)]
pub struct RestoredDoc {
    pub id: String,
    pub name: String,
    pub file: Option<OnDisk>,
    pub text: String,
    pub dirty: bool,
    pub remote: Option<RemoteOrigin>,
}

pub struct Restored {
    pub docs: Vec<RestoredDoc>,
    pub active: Option<String>,
    pub recent: Vec<String>,
    /// Every draft the session named was read. Only then may drafts nobody
    /// claims be deleted; one unreadable draft keeps them all.
    pub complete: bool,
}

/// The session in `store`, or `None` when there is none.
pub fn restore(store: &SessionStore) -> Option<Restored> {
    let session = store.load()?;
    let pane = session.panes.get(&session.active_pane);
    // Tab order comes from the pane; a document no pane names still comes back
    // (at the end), because it may hold the only copy of something.
    let mut order: Vec<&SessionDocument> = Vec::new();
    if let Some(pane) = pane {
        for id in &pane.tabs {
            order.extend(session.documents.iter().find(|d| &d.doc_id == id));
        }
    }
    for doc in &session.documents {
        if !order.iter().any(|d| d.doc_id == doc.doc_id) {
            order.push(doc);
        }
    }

    let mut complete = true;
    let mut docs = Vec::new();
    for stored in order {
        let file = stored.path.as_ref().map(|path| OnDisk {
            path: PathBuf::from(path),
            encoding: stored.encoding.clone(),
            bom: stored.bom,
            eol: stored.eol,
            stamp: stored.stamp,
        });
        // A server tab always has a draft: the start never goes on the network.
        let remote = stored.extra.get("remote").and_then(|value| serde_json::from_value::<RemoteOrigin>(value.clone()).ok()).map(|mut origin| {
            origin.encoding = stored.encoding.clone();
            origin.bom = stored.bom;
            origin.eol = stored.eol;
            origin
        });
        let draft = if stored.dirty || remote.is_some() {
            match store.read_draft(&stored.doc_id) {
                Ok(draft) => draft,
                Err(error) => {
                    eprintln!("uwunotes: draft of {} unreadable: {error}", stored.name);
                    complete = false;
                    None
                }
            }
        } else {
            None
        };
        if let Some(origin) = remote {
            match draft {
                Some(text) => docs.push(RestoredDoc { id: stored.doc_id.clone(), name: stored.name.clone(), file: None, text, dirty: stored.dirty, remote: Some(origin) }),
                None => eprintln!("uwunotes: {} from {} has no draft; open it again", stored.name, origin.host_name),
            }
            continue;
        }
        let doc = match (draft, file) {
            (Some(text), file) => Some(RestoredDoc { id: stored.doc_id.clone(), name: stored.name.clone(), file, text, dirty: true, remote: None }),
            // A large file comes back as its path; the tab shows it read-only.
            (None, Some(file)) if is_large_file(&file.path) => Some(RestoredDoc {
                id: stored.doc_id.clone(),
                name: stored.name.clone(),
                text: String::new(),
                dirty: false,
                file: Some(file),
                remote: None,
            }),
            (None, Some(file)) => read_file(&file.path, None).ok().map(|loaded| RestoredDoc {
                id: stored.doc_id.clone(),
                name: stored.name.clone(),
                text: loaded.text,
                dirty: false,
                file: Some(OnDisk {
                    path: file.path,
                    encoding: loaded.encoding,
                    bom: loaded.bom,
                    eol: loaded.eol,
                    stamp: Some(loaded.stamp),
                }),
                remote: None,
            }),
            // An untitled note that was empty when the session was written.
            (None, None) if !stored.dirty => {
                Some(RestoredDoc { id: stored.doc_id.clone(), name: stored.name.clone(), file: None, text: String::new(), dirty: false, remote: None })
            }
            (None, None) => None,
        };
        docs.extend(doc);
    }
    Some(Restored {
        docs,
        active: pane.and_then(|p| p.active.clone()),
        recent: session.recent_files,
        complete,
    })
}

/// What `persist` writes for one tab.
pub struct DocSnapshot<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub file: Option<&'a OnDisk>,
    pub remote: Option<&'a RemoteOrigin>,
    pub dirty: bool,
}

pub fn snapshot<'a>(docs: impl IntoIterator<Item = DocSnapshot<'a>>, active: &str, recent: &[String]) -> (StoredSession, HashSet<String>) {
    let mut documents = Vec::new();
    let mut tabs = Vec::new();
    let mut drafts = HashSet::new();
    for doc in docs {
        tabs.push(doc.id.to_owned());
        if doc.dirty || doc.remote.is_some() {
            drafts.insert(doc.id.to_owned());
        }
        let mut extra = serde_json::Map::new();
        if let Some(origin) = doc.remote {
            extra.insert("remote".into(), serde_json::to_value(origin).unwrap_or_default());
        }
        let (encoding, bom, eol) = match (doc.file, doc.remote) {
            (Some(f), _) => (f.encoding.clone(), f.bom, f.eol),
            (None, Some(r)) => (r.encoding.clone(), r.bom, r.eol),
            (None, None) => ("UTF-8".into(), false, Eol::default()),
        };
        documents.push(SessionDocument {
            doc_id: doc.id.to_owned(),
            path: doc.file.map(|f| f.path.to_string_lossy().into_owned()),
            name: doc.name.to_owned(),
            encoding,
            bom,
            eol,
            language: None,
            // shortcut: caret and scroll position are not kept yet; the editor
            // core (N4) owns them and adds them here.
            cursor: 0,
            scroll_top: 0.0,
            dirty: doc.dirty,
            stamp: doc.file.and_then(|f| f.stamp),
            extra,
        });
    }
    let session = StoredSession {
        version: SESSION_VERSION,
        documents,
        panes: BTreeMap::from([(PANE.to_owned(), SessionPane { tabs, active: Some(active.to_owned()) })]),
        active_pane: PANE.to_owned(),
        recent_files: recent.to_vec(),
        ..Default::default()
    };
    (session, drafts)
}

/// "neu 1", "neu 2", …: the lowest number no open note uses, like Notepad++.
pub fn untitled_name<'a>(taken: impl IntoIterator<Item = &'a str>) -> String {
    let used: HashSet<u32> = taken
        .into_iter()
        .filter_map(|name| name.strip_prefix("neu ")?.parse().ok())
        .collect();
    let number = (1..).find(|n| !used.contains(n)).unwrap_or(1);
    format!("neu {number}")
}

pub fn new_id() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    format!("n{millis}-{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

pub fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned())
}

/// Most recent first, no duplicates, at most 10 (Notepad++'s default).
pub fn remember(recent: &mut Vec<String>, path: &Path) {
    let path = path.to_string_lossy().into_owned();
    recent.retain(|p| p != &path);
    recent.insert(0, path);
    recent.truncate(10);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untitled_notes_take_the_lowest_free_number() {
        assert_eq!(untitled_name([]), "neu 1");
        assert_eq!(untitled_name(["neu 1", "neu 3", "a.txt"]), "neu 2");
    }

    #[test]
    fn recent_files_move_to_the_front() {
        let mut recent = vec!["/a".to_owned(), "/b".to_owned()];
        remember(&mut recent, Path::new("/b"));
        assert_eq!(recent, ["/b", "/a"]);
    }

    #[test]
    fn notes_files_and_drafts_survive_a_restart() {
        let data = tempfile::tempdir().unwrap();
        let file = data.path().join("todo.txt");
        std::fs::write(&file, "on disk\n").unwrap();
        let store = SessionStore::new(data.path().join("session"));

        let on_disk = OnDisk::new_file(file.clone());
        let docs = [
            DocSnapshot { id: "a", name: "neu 1", file: None, remote: None, dirty: true },
            DocSnapshot { id: "b", name: "todo.txt", file: Some(&on_disk), remote: None, dirty: false },
            DocSnapshot { id: "c", name: "neu 2", file: None, remote: None, dirty: false },
        ];
        let (session, drafts) = snapshot(docs, "b", &["/x".to_owned()]);
        assert_eq!(drafts, HashSet::from(["a".to_owned()]));
        store.write_draft("a", "unsaved note").unwrap();
        store.save(&session).unwrap();

        let restored = restore(&SessionStore::new(data.path().join("session"))).unwrap();
        assert!(restored.complete);
        assert_eq!(restored.active.as_deref(), Some("b"));
        assert_eq!(restored.recent, ["/x"]);
        let texts: Vec<_> = restored.docs.iter().map(|d| (d.name.as_str(), d.text.as_str(), d.dirty)).collect();
        assert_eq!(texts, [("neu 1", "unsaved note", true), ("todo.txt", "on disk\n", false), ("neu 2", "", false)]);
        assert!(restored.docs[1].file.as_ref().unwrap().stamp.is_some());
    }

    #[test]
    fn server_tabs_come_back_from_their_draft() {
        let data = tempfile::tempdir().unwrap();
        let store = SessionStore::new(data.path());
        let origin = RemoteOrigin {
            host_id: uuid::Uuid::nil(),
            host_name: "web1".into(),
            path: "/etc/hosts".into(),
            sudo: true,
            stamp: None,
            encoding: "windows-1252".into(),
            bom: false,
            eol: Eol::Crlf,
        };
        let docs = [DocSnapshot { id: "r", name: "hosts", file: None, remote: Some(&origin), dirty: false }];
        let (session, drafts) = snapshot(docs, "r", &[]);
        // Clean, and still a draft: the start never connects.
        assert_eq!(drafts, HashSet::from(["r".to_owned()]));
        store.write_draft("r", "127.0.0.1 localhost\n").unwrap();
        store.save(&session).unwrap();

        let restored = restore(&store).unwrap();
        let doc = &restored.docs[0];
        let back = doc.remote.as_ref().unwrap();
        assert_eq!((back.host_name.as_str(), back.path.as_str(), back.sudo), ("web1", "/etc/hosts", true));
        assert_eq!((back.encoding.as_str(), back.eol), ("windows-1252", Eol::Crlf));
        assert_eq!((doc.text.as_str(), doc.dirty), ("127.0.0.1 localhost\n", false));
        assert_eq!(origin.name(), "hosts");
    }

    #[test]
    fn a_dirty_note_without_its_draft_is_dropped_and_a_missing_file_too() {
        let data = tempfile::tempdir().unwrap();
        let store = SessionStore::new(data.path());
        let gone = OnDisk::new_file(data.path().join("gone.txt"));
        let docs = [
            DocSnapshot { id: "a", name: "neu 1", file: None, remote: None, dirty: true },
            DocSnapshot { id: "b", name: "gone.txt", file: Some(&gone), remote: None, dirty: false },
        ];
        store.save(&snapshot(docs, "a", &[]).0).unwrap();
        assert!(restore(&store).unwrap().docs.is_empty());
    }
}

/// From this size on a file opens read-only in the large-file view.
/// shortcut: fixed at the Tauri default (20 MB) until the setting comes over.
pub fn is_large_file(path: &std::path::Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| uwunotes_editor::large::is_large(m.len(), uwunotes_editor::large::DEFAULT_LARGE_FILE_MB))
}
