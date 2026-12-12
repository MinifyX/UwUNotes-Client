/**
 * The open documents.
 *
 * A document is its metadata (where it came from, how to write it back) plus a
 * CodeMirror {@link EditorState}, which holds the text, the selection and the
 * undo history. The state lives here rather than in React, for two reasons:
 *
 * 1. **Typing must not re-render the app.** CodeMirror updates its own DOM. If
 *    every keystroke went through `useState`, the whole window would redraw to
 *    show a character that is already on screen.
 * 2. **A tab keeps its undo history.** Switching away and back hands the same
 *    `EditorState` to the pane's editor, so Ctrl+Z still reaches yesterday.
 *
 * React subscribes to {@link subscribeDocuments}, which fires when *metadata*
 * changes — a name, the dirty flag, an encoding — and not when text does. The
 * one exception is the dirty flag itself, which is recomputed on every edit;
 * see {@link setDocState}. Whoever does need to hear about typing — the draft
 * flush, an untitled note's title — subscribes to {@link subscribeText}, which
 * names the document and costs a listener call, not a render. Whoever follows
 * the caret or the parse as well — the status bar, the outline, the preview —
 * subscribes to {@link subscribeDocState}, which fires on every new state.
 */

import { EditorState, Text, type Extension } from '@codemirror/state';
import type { EncodingLabel, Eol, FileStamp, LoadedFile, RemoteOrigin } from './api';
import { t } from './i18n';
import { detectFileLanguage, detectNoteLanguage } from './note-language';
import { noteTitle } from './note-title';
import { getSettings } from './settings';
import type { TabColor } from './tabs';

export type DocId = string;

/** Everything about a document that is not its text. Serialises into the session. */
export type DocMeta = {
  id: DocId;
  /** `null` until the buffer is saved somewhere. */
  path: string | null;
  /**
   * The file name. For a buffer that was never saved, the title its first line
   * gives it, or `Neu n` while it has none — see `lib/note-title.ts`.
   */
  name: string;
  /**
   * The `Neu n` number of a buffer that was never saved, `null` once it has a
   * file. Kept separately because the tab shows a title instead, and the
   * counter must still know which numbers are taken.
   */
  untitled: number | null;
  encoding: EncodingLabel;
  bom: boolean;
  eol: Eol;
  /** The file mixed line endings when it was read. Shown once, in the status bar. */
  mixedEol: boolean;
  /** A language the user picked by hand; `null` means "decide by file name". */
  languageOverride: string | null;
  /** Differs from the text on disk. */
  dirty: boolean;
  /** What was on disk when we last read or wrote it, for detecting outside edits. */
  stamp: FileStamp | null;
  /** The file could not be decoded cleanly — characters were replaced. */
  lossy: boolean;
  /** NUL bytes: almost certainly not text. Saving is blocked until confirmed. */
  binary: boolean;
  /** The file is read-only on disk; saving asks before clearing the flag. */
  readOnly: boolean;
  /** Set when the file changed on disk behind our back and we have not reloaded. */
  staleOnDisk: boolean;
  /**
   * Kept at the left of its tab bar and spared by "close all/others/right".
   * Optional, like `color`, because only the session and the tab menu ever set
   * it — every other place that builds a document can stay unaware of both.
   */
  pinned?: boolean;
  /** A colour stripe on the tab, picked from its context menu. See `lib/tabs.ts`. */
  color?: TabColor;
  /**
   * For a buffer without a path: the language its text looks like, guessed
   * by `lib/note-language.ts` — so far only `markdown`. Below a language
   * picked by hand; see `resolveLanguage`.
   */
  detectedLanguage?: string;
  /**
   * A file on a server (`lib/remote.ts`). Such a tab has `path: null` like a
   * note, so ask {@link isNote} rather than `path === null` for "is a note".
   */
  remote?: RemoteOrigin;
};

/** A buffer that lives only in the app: no file on disk, none on a server. */
export function isNote(meta: Pick<DocMeta, 'path' | 'remote'>): boolean {
  return meta.path === null && !meta.remote;
}

/** `host:/etc/nginx/nginx.conf`, for the status bar and the print header. */
export function remoteLabel(origin: RemoteOrigin): string {
  return `${origin.hostName}:${origin.path}`;
}

/** The tab tooltip and the window title. Kept here so the stores need not import `lib/remote.ts`. */
export function remoteTitle(origin: RemoteOrigin): string {
  const where = `${origin.hostName}: ${origin.path}`;
  return origin.sudo ? t('{where} (sudo)', { where }) : where;
}

export type Doc = {
  meta: DocMeta;
  state: EditorState;
  /** The text as it is on disk. The dirty flag is `state.doc` against this. */
  savedDoc: Text;
  /**
   * Bumped whenever the text changes. Lets the draft flush tell "this draft is
   * already on disk" from "this one changed" without comparing whole texts.
   */
  textVersion: number;
};

const docs = new Map<DocId, Doc>();
const listeners = new Set<() => void>();
const textListeners = new Set<(id: DocId) => void>();
const stateListeners = new Set<(id: DocId) => void>();
/** Bumped on every metadata change, so `useSyncExternalStore` has a snapshot to compare. */
let version = 0;
let docCounter = 0;
let untitledCounter = 0;

function announce() {
  version += 1;
  for (const listener of listeners) listener();
}

export function subscribeDocuments(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/**
 * Called with the document's id whenever its text changes — on every
 * keystroke, so a listener should do no more than start a timer.
 */
export function subscribeText(listener: (id: DocId) => void): () => void {
  textListeners.add(listener);
  return () => textListeners.delete(listener);
}

/**
 * Called with the document's id whenever its `EditorState` is replaced: an
 * edit, a caret move, a bookmark, a grammar arriving, the background parser
 * getting further. Every editor transaction is written back here (see
 * `components/EditorPane.tsx`), and so is every change made to a document
 * that is not on screen, so this hears both — which an `updateListener` in
 * the editor, seeing only mounted views, would not.
 *
 * It is what the status bar, the word count, the outline, the bookmark list
 * and the preview follow instead of polling every frame: nothing runs while
 * nothing changes. A listener should compare identities (`Text` and the
 * selection are immutable) and start a timer for anything that costs more.
 */
export function subscribeDocState(listener: (id: DocId) => void): () => void {
  stateListeners.add(listener);
  return () => stateListeners.delete(listener);
}

function stateChanged(id: DocId) {
  for (const listener of stateListeners) listener(id);
}

function textChanged(doc: Doc) {
  doc.textVersion += 1;
  for (const listener of textListeners) listener(doc.meta.id);
}

export function documentsVersion(): number {
  return version;
}

export function getDoc(id: DocId): Doc | undefined {
  return docs.get(id);
}

export function getMeta(id: DocId): DocMeta | undefined {
  return docs.get(id)?.meta;
}

export function allDocs(): Doc[] {
  return [...docs.values()];
}

/**
 * Different in every run. A note's Zeitreise history is keyed by its id and
 * outlives the run, so the first new buffer of tomorrow must not be called
 * `doc-1-0` again and inherit the versions of today's.
 */
const RUN = Date.now().toString(36);

export function newDocId(): DocId {
  docCounter += 1;
  return `doc-${docCounter}-${version}-${RUN}`;
}

/** The next free `Neu n` number. */
export function nextUntitledNumber(): number {
  untitledCounter += 1;
  return untitledCounter;
}

/** `Neu 1`, `Neu 2`, … — the name of an untitled buffer with nothing in it yet. */
export function untitledName(number: number): string {
  return `Neu ${number}`;
}

/** `Neu 1`, `Neu 2`, … The German name is what `t()` translates in the tab. */
export function nextUntitledName(): string {
  return untitledName(nextUntitledNumber());
}

/**
 * The name to show for a document: its own, except for an untitled buffer that
 * still carries the stored `Neu n`, which is shown in the user's language.
 *
 * The stored name stays German on purpose — the session and the legacy
 * `Neu n` parser read it back — so the translation happens here, at display.
 */
export function displayName(meta: Pick<DocMeta, 'name' | 'untitled'>): string {
  if (meta.untitled !== null && meta.name === untitledName(meta.untitled)) {
    return t('Neu {n}', { n: meta.untitled });
  }
  return meta.name;
}

/**
 * The extensions every document's state starts with.
 *
 * Set once by `editor/setup.ts` at start-up, because the editor module imports
 * this one and not the other way round. Keeping the reference here means a
 * state can be built from a file without dragging the whole CodeMirror stack
 * into the session loader.
 */
let baseExtensions: () => Extension = () => [];

export function setBaseExtensions(factory: () => Extension) {
  baseExtensions = factory;
}

function stateFor(text: string): EditorState {
  return EditorState.create({ doc: text, extensions: baseExtensions() });
}

type OpenInit = {
  id?: DocId;
  path: string | null;
  name: string;
  text: string;
  encoding?: EncodingLabel;
  bom?: boolean;
  eol?: Eol;
  mixedEol?: boolean;
  languageOverride?: string | null;
  stamp?: FileStamp | null;
  lossy?: boolean;
  binary?: boolean;
  /** For a restored draft: the text differs from disk from the first moment. */
  dirty?: boolean;
  /** The `Neu n` number, for a buffer without a path. */
  untitled?: number | null;
  remote?: RemoteOrigin;
};

/** Puts a document in the store and returns its id. */
export function openDoc(init: OpenInit): DocId {
  const settings = getSettings();
  const id = init.id ?? newDocId();
  const state = stateFor(init.text);
  const doc: Doc = {
    meta: {
      id,
      path: init.path,
      name: init.name,
      untitled: init.path === null && !init.remote ? (init.untitled ?? null) : null,
      encoding: init.encoding ?? settings.defaultEncoding,
      bom: init.bom ?? false,
      eol: init.eol ?? settings.defaultEol,
      mixedEol: init.mixedEol ?? false,
      languageOverride: init.languageOverride ?? null,
      dirty: init.dirty ?? false,
      stamp: init.stamp ?? null,
      lossy: init.lossy ?? false,
      binary: init.binary ?? false,
      readOnly: init.stamp?.readOnly ?? false,
      staleOnDisk: false,
      remote: init.remote,
      // Guessed once here for a note that arrives with text — a restored
      // draft, a note from the trash, a version opened as a tab; typing
      // refreshes it later (`lib/notebook.ts`).
      detectedLanguage:
        !init.languageOverride && init.text
          ? ((init.path === null && !init.remote
              ? detectNoteLanguage(init.text)
              : detectFileLanguage(init.text)) ?? undefined)
          : undefined,
    },
    state,
    // A document that starts dirty (a restored draft) has no disk text to
    // compare against, so an empty document stands in: anything is different.
    savedDoc: init.dirty ? Text.empty : state.doc,
    textVersion: 0,
  };
  docs.set(id, doc);
  announce();
  return id;
}

/** A file that came back from {@link import('./api').readTextFile}. */
export function openLoadedFile(file: LoadedFile, name: string, id?: DocId): DocId {
  return openDoc({
    id,
    path: file.path,
    name,
    text: file.text,
    encoding: file.encoding,
    bom: file.bom,
    eol: file.eol,
    mixedEol: file.mixedEol,
    stamp: file.stamp,
    lossy: file.lossy,
    binary: file.binary,
  });
}

/**
 * A buffer with no path, named `Neu n` — or, when it starts with text, after
 * its first line and with the dirty dot on.
 *
 * Text that exists nowhere else (a Zeitreise version opened as a tab, say) is
 * unsaved by definition. A clean buffer would close without going to the
 * trash and leave no draft behind on quit, and the text would simply be gone.
 */
export function openUntitled(text = ''): DocId {
  const untitled = nextUntitledNumber();
  if (text === '') return openDoc({ path: null, name: untitledName(untitled), text, untitled });
  return openDoc({
    path: null,
    name: noteTitle(text.slice(0, 4_000)) ?? untitledName(untitled),
    text,
    untitled,
    dirty: true,
  });
}

/**
 * Takes the state a pane's editor produced.
 *
 * The dirty flag is recomputed here rather than tracked, so undoing back to
 * the saved text clears the dot on the tab. `Text.eq` compares lengths first,
 * which is the common case while typing; only an edit that keeps the length
 * exactly the same costs a walk of the tree.
 *
 * Listeners are told only when something they can see changed — otherwise
 * typing would re-render the window, which is the thing this store exists to
 * avoid.
 */
export function setDocState(id: DocId, state: EditorState) {
  const doc = docs.get(id);
  if (!doc) return;
  if (state === doc.state) return;
  const changed = state.doc !== doc.state.doc;
  doc.state = state;
  if (changed) textChanged(doc);
  const dirty = !state.doc.eq(doc.savedDoc);
  if (dirty !== doc.meta.dirty) {
    doc.meta = { ...doc.meta, dirty };
    announce();
  }
  stateChanged(id);
}

/** Replaces the text, keeping the undo history — for reloading from disk. */
export function replaceDocText(id: DocId, text: string) {
  const doc = docs.get(id);
  if (!doc) return;
  doc.state = doc.state.update({
    changes: { from: 0, to: doc.state.doc.length, insert: text },
  }).state;
  textChanged(doc);
  announce();
  stateChanged(id);
}

export function patchMeta(id: DocId, patch: Partial<Omit<DocMeta, 'id'>>) {
  const doc = docs.get(id);
  if (!doc) return;
  doc.meta = { ...doc.meta, ...patch };
  announce();
}

/**
 * After a successful write: `written` is now what is on disk.
 *
 * `written` is the text that actually went out, which is not always the text
 * in the document by the time the write returns: typing during the save lands
 * in between. Taking the current text instead would call those keystrokes
 * saved and drop the draft that is their only copy.
 */
export function markSaved(id: DocId, path: string, name: string, stamp: FileStamp, written?: Text) {
  const doc = docs.get(id);
  if (!doc) return;
  doc.savedDoc = written ?? doc.state.doc;
  doc.meta = {
    ...doc.meta,
    path,
    name,
    untitled: null,
    stamp,
    dirty: !doc.state.doc.eq(doc.savedDoc),
    staleOnDisk: false,
    readOnly: stamp.readOnly,
    // "Save as" on a server tab: it is a local file from now on.
    remote: undefined,
  };
  announce();
}

/**
 * After a successful upload: like {@link markSaved}, but the document keeps
 * `path: null` and `remote` takes the new server stamp.
 */
export function markRemoteSaved(id: DocId, remote: RemoteOrigin, written: Text) {
  const doc = docs.get(id);
  if (!doc) return;
  doc.savedDoc = written;
  doc.meta = { ...doc.meta, remote, dirty: !doc.state.doc.eq(written), staleOnDisk: false };
  announce();
}

/** The tab already showing this server file, if one is. */
export function findByRemote(hostId: string, path: string): DocId | null {
  for (const doc of docs.values()) {
    const remote = doc.meta.remote;
    if (remote && remote.hostId === hostId && remote.path === path) return doc.meta.id;
  }
  return null;
}

/** After reloading from disk: same deal, but the text came the other way. */
export function markReloaded(id: DocId, file: LoadedFile) {
  const doc = docs.get(id);
  if (!doc) return;
  replaceDocText(id, file.text);
  doc.savedDoc = doc.state.doc;
  doc.meta = {
    ...doc.meta,
    encoding: file.encoding,
    bom: file.bom,
    eol: file.eol,
    mixedEol: file.mixedEol,
    stamp: file.stamp,
    lossy: file.lossy,
    // What the file is now, not what it was when it was first opened: a file
    // that stopped being binary or read-only must stop being treated as one.
    binary: file.binary,
    readOnly: file.stamp.readOnly,
    dirty: false,
    staleOnDisk: false,
  };
  announce();
}

/**
 * Forces the dirty flag on by forgetting what was on disk.
 *
 * For a file that vanished underneath us. Setting `dirty` through
 * {@link patchMeta} would not survive, because {@link setDocState} recomputes
 * the flag against `savedDoc` on the next editor update and would quietly clear
 * it again — leaving a tab that closes without a word and takes the only
 * remaining copy of the text with it.
 */
export function forgetSavedText(id: DocId) {
  const doc = docs.get(id);
  if (!doc) return;
  doc.savedDoc = Text.empty;
  doc.meta = { ...doc.meta, dirty: true, stamp: null, staleOnDisk: false };
  announce();
}

export function closeDoc(id: DocId) {
  if (docs.delete(id)) announce();
}

/** The text as one string, for saving and for the draft file. */
export function docText(id: DocId): string {
  return docs.get(id)?.state.doc.toString() ?? '';
}

/** Is this file already open? Paths are compared as the OS gave them to us. */
export function findByPath(path: string): DocId | null {
  for (const doc of docs.values()) {
    if (doc.meta.path && samePath(doc.meta.path, path)) return doc.meta.id;
  }
  return null;
}

/**
 * Windows paths differ in case and in slash without meaning a different file;
 * on anything else they do not. `navigator.platform` is deprecated but still
 * the only thing available before the first `appInfo()` call returns.
 */
const CASE_INSENSITIVE = navigator.userAgent.includes('Windows');

export function samePath(a: string, b: string): boolean {
  const normalise = (path: string) => {
    // A backslash is a separator only on Windows; elsewhere it is a character
    // a file name may contain, and `a\b` is not `a/b`.
    const slashed = (CASE_INSENSITIVE ? path.replace(/\\/g, '/') : path).replace(/\/+$/, '');
    return CASE_INSENSITIVE ? slashed.toLowerCase() : slashed;
  };
  return normalise(a) === normalise(b);
}

/** Any document with unsaved changes — the close guard asks about these. */
export function dirtyDocs(): DocMeta[] {
  return allDocs()
    .map((doc) => doc.meta)
    .filter((meta) => meta.dirty);
}

/**
 * Resets the store. Only for the session loader, which builds the whole set of
 * documents at once and must not inherit anything from a failed earlier try.
 */
export function clearDocuments() {
  docs.clear();
  untitledCounter = 0;
  announce();
}

/** Keeps `Neu n` from starting at 1 again after a session restore. */
export function seedUntitledCounter(highest: number) {
  untitledCounter = Math.max(untitledCounter, highest);
}
