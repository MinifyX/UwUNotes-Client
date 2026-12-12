/**
 * The notebook: untitled notes that name themselves, and the note trash.
 *
 * Closing never asks "save or discard?" any more — not the window and not a
 * tab. The window keeps everything through the session and its drafts
 * (`lib/session.ts`); a single tab with unsaved changes hands its text to the
 * trash here, next to the session on disk, and the user gets it back from the
 * sidebar's notebook view, from the toast that says where it went, or with
 * Ctrl+Shift+T. Nobody has to decide between keeping and throwing away at the
 * moment they only wanted a tab gone.
 *
 * This module holds the page's copy of the trash listing (Rust has the
 * entries), the stack Ctrl+Shift+T pops, and the timer that renames an
 * untitled note after its first line. It never asks a question except before
 * emptying the whole trash — the one thing here that destroys text.
 *
 * It does NOT import `lib/files.ts`: files imports this to close tabs, and the
 * restore path below needs nothing from there but a file read.
 *
 * A trashed tab carries its document id, pin, colour and bookmarks along. The
 * id matters most: an untitled note's Zeitreise history is filed under it, and
 * a note restored under a fresh id would come back without its past.
 */

import type { EditorState } from '@codemirror/state';
import { useSyncExternalStore } from 'react';
import {
  deleteTrash,
  emptyTrash as emptyTrashOnDisk,
  listTrash,
  readTextFile,
  readTrash,
  trashNote,
  type TrashEntry,
  type TrashSummary,
} from './api';
import { bookmarksForSession, restoreBookmarks, sanitizeBookmarkLines } from './bookmarks';
import { createClosedStack } from './closed-tabs';
import {
  docText,
  findByPath,
  findByRemote,
  getDoc,
  getMeta,
  isNote,
  nextUntitledNumber,
  openDoc,
  openLoadedFile,
  patchMeta,
  setDocState,
  subscribeText,
  untitledName,
  type DocId,
} from './documents';
import { moveNoteHistory } from './history';
import { t } from './i18n';
import { detectNoteLanguage } from './note-language';
import { noteTitle } from './note-title';
import { emitNyu } from './nyu-events';
import { ask } from './prompt';
import { sanitizeRemoteOrigin } from './remote';
import { sanitizeTabColor } from './tabs';
import { toast } from './toast';
import { activateDoc, showDocNext } from './workspace';
import { applyDocLanguage } from '../editor/setup';

/* ── The trash, as the page last saw it ────────────────── */

let trash: readonly TrashSummary[] = [];
const listeners = new Set<() => void>();

function setTrash(next: readonly TrashSummary[]) {
  trash = next;
  for (const listener of listeners) listener();
}

function subscribeTrash(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function trashEntries(): readonly TrashSummary[] {
  return trash;
}

export function useTrash(): readonly TrashSummary[] {
  return useSyncExternalStore(subscribeTrash, trashEntries);
}

/** Reads the listing from disk again. Rust sweeps old entries on every write. */
export async function refreshTrash(): Promise<void> {
  try {
    setTrash(await listTrash());
  } catch {
    // The view keeps what it had. An unreadable trash directory is not worth
    // a toast on every start; restoring an entry reports its own failure.
  }
}

function forgetEntry(id: string) {
  closedTabs.forgetTrash(id);
  if (trash.some((entry) => entry.id === id)) setTrash(trash.filter((entry) => entry.id !== id));
}

/* ── Closing into the trash ────────────────────────────── */

/**
 * What Ctrl+Shift+T brings back, in close order: clean files by path, and
 * tabs with unsaved changes by their trash entry.
 */
export const closedTabs = createClosedStack();

/**
 * Whether closing this tab has to put its text somewhere first.
 *
 * Unsaved changes, yes — except an untitled tab with nothing but whitespace in
 * it, which is not a note anybody will look for.
 */
export function needsTrash(id: DocId): boolean {
  const doc = getDoc(id);
  if (!doc?.meta.dirty) return false;
  if (isNote(doc.meta) && doc.state.doc.toString().trim() === '') return false;
  return true;
}

/**
 * Writes a tab's unsaved text to the trash and remembers it for Ctrl+Shift+T.
 *
 * Rejects when the text did not reach the disk; the caller keeps the tab open
 * then, because the tab is the only copy left.
 */
export async function putInTrash(id: DocId): Promise<TrashSummary> {
  const meta = getMeta(id);
  if (!meta) throw new Error(`no document ${id}`);
  const summary = await trashNote({
    name: meta.name,
    path: meta.path,
    text: docText(id),
    encoding: meta.encoding,
    bom: meta.bom,
    eol: meta.eol,
    language: meta.languageOverride,
    untitled: meta.untitled,
    docId: meta.id,
    // `undefined` stays out of the JSON, so a plain tab writes what it did.
    pinned: meta.pinned || undefined,
    color: meta.color,
    bookmarks: bookmarksForSession(id),
    // A server tab comes back as one: saving uploads again, with the conflict check.
    remote: meta.remote,
  });
  closedTabs.push({ kind: 'trash', id: summary.id });
  // The new entry on top straight away; Rust may also have swept old ones,
  // which the next refresh picks up.
  setTrash([summary, ...trash.filter((entry) => entry.id !== summary.id)]);
  emitNyu('note-trashed');
  return summary;
}

/**
 * The toast after closing tabs into the trash, with the way back on it. Plain
 * words in both tones: it is about text that is no longer on screen.
 */
export function announceTrashed(entries: readonly TrashSummary[]): void {
  const [only] = entries;
  if (!only) return;
  const label = t('Wiederherstellen');
  if (entries.length === 1) {
    toast('info', t('„{name}“ liegt im Papierkorb', { name: only.name }), {
      label,
      run: () => void restoreTrashed(only.id),
    });
    return;
  }
  toast(
    'info',
    t('{count} ungespeicherte Notizen liegen im Papierkorb', { count: entries.length }),
    {
      label,
      // Oldest first, so the last one closed ends up as the active tab — the
      // same order Ctrl+Shift+T would have produced.
      run: () => {
        void (async () => {
          for (const entry of [...entries].reverse()) await restoreTrashed(entry.id);
        })();
      },
    },
  );
}

/* ── Bringing a note back ──────────────────────────────── */

/**
 * Opens a trash entry as a tab again and then removes it from the trash.
 *
 * In that order: if the delete fails the note is in the trash twice over —
 * once as a tab — which is untidy and loses nothing.
 */
export async function restoreTrashed(id: string): Promise<boolean> {
  let entry: TrashEntry | null;
  try {
    entry = await readTrash(id);
  } catch {
    toast('error', t('Die Notiz ließ sich nicht aus dem Papierkorb holen.'));
    return false;
  }
  if (!entry) {
    // Already gone — restored in another way, or swept for its age.
    forgetEntry(id);
    return false;
  }
  await openTrashed(entry);
  forgetEntry(id);
  await deleteTrash(id).catch(() => undefined);
  emitNyu('note-restored');
  return true;
}

/**
 * A trashed note, as a tab with unsaved changes.
 *
 * One with a file that still reads opens that file, with the trashed text as
 * the edit on top — so Ctrl+Z goes back to what is on disk, and the dirty dot
 * is honest. One whose file is gone, or never existed, opens as text without a
 * disk copy behind it, exactly like a restored draft.
 */
async function openTrashed(entry: TrashEntry): Promise<DocId> {
  const remote = entry.path ? undefined : sanitizeRemoteOrigin(entry.remote);
  if (remote) {
    const open = findByRemote(remote.hostId, remote.path);
    const doc = open ? getDoc(open) : undefined;
    if (open && doc && !doc.meta.dirty) {
      setDocState(open, withText(doc.state, entry.text));
      activateDoc(open);
      return open;
    }
    // Open with edits of its own: the text comes back as a plain note below.
    if (!open) {
      const id = openDoc({
        path: null,
        name: entry.name,
        text: entry.text,
        encoding: entry.encoding,
        bom: entry.bom,
        eol: entry.eol,
        languageOverride: entry.language,
        remote,
        dirty: true,
      });
      restoreTabExtras(id, entry);
      showDocNext(id);
      await applyDocLanguage(id);
      return id;
    }
  }
  if (entry.path) {
    const open = findByPath(entry.path);
    const doc = open ? getDoc(open) : undefined;
    if (open && doc && !doc.meta.dirty) {
      setDocState(open, withText(doc.state, entry.text));
      activateDoc(open);
      return open;
    }
    // Open with edits of its own: those are not overwritten. The trashed text
    // comes back beside it as a note of its own instead.
    if (!open) {
      const file = await readTextFile(entry.path).catch(() => null);
      if (file) {
        const id = openLoadedFile(file, entry.name);
        const loaded = getDoc(id);
        if (loaded) setDocState(id, withText(loaded.state, entry.text));
        patchMeta(id, {
          encoding: entry.encoding,
          bom: entry.bom,
          eol: entry.eol,
          languageOverride: entry.language,
        });
        restoreTabExtras(id, entry);
        showDocNext(id);
        await applyDocLanguage(id);
        return id;
      }
      const id = openDoc({
        path: entry.path,
        name: entry.name,
        text: entry.text,
        encoding: entry.encoding,
        bom: entry.bom,
        eol: entry.eol,
        languageOverride: entry.language,
        dirty: true,
      });
      restoreTabExtras(id, entry);
      showDocNext(id);
      await applyDocLanguage(id);
      return id;
    }
  }

  // A fresh number rather than the stored one: the old `Neu 3` may well be
  // taken by now, and the name comes from the first line anyway.
  const untitled = nextUntitledNumber();
  // The old id where it is free, so the note's Zeitreise is simply still
  // there. Taken (the same entry restored twice, a hand-edited file), the
  // versions move to the fresh id instead of staying behind where no tab
  // will ever ask for them.
  const previousId = storedDocId(entry.docId);
  const reuse = previousId && !getDoc(previousId) ? previousId : undefined;
  const id = openDoc({
    id: reuse,
    path: null,
    name: noteTitle(entry.text) ?? untitledName(untitled),
    untitled,
    text: entry.text,
    encoding: entry.encoding,
    bom: entry.bom,
    eol: entry.eol,
    languageOverride: entry.language,
    dirty: true,
  });
  if (previousId && !reuse) await moveNoteHistory(previousId, id);
  restoreTabExtras(id, entry);
  showDocNext(id);
  await applyDocLanguage(id);
  return id;
}

/**
 * A document id read back from a trash file, or `undefined` when it is not
 * one. The file is on the user's disk and may have been edited, and the id
 * ends up naming a history in Rust, so only the shape `newDocId` mints passes.
 */
function storedDocId(raw: unknown): string | undefined {
  return typeof raw === 'string' && /^doc-[0-9a-z-]{1,80}$/.test(raw) ? raw : undefined;
}

/**
 * Pin, colour and bookmarks, before the tab is shown — the workspace orders a
 * pinned tab when it places it.
 */
function restoreTabExtras(id: DocId, entry: TrashEntry): void {
  const color = sanitizeTabColor(entry.color);
  if (entry.pinned === true || color) patchMeta(id, { pinned: entry.pinned === true, color });
  restoreBookmarks(id, sanitizeBookmarkLines(entry.bookmarks));
}

function withText(state: EditorState, text: string): EditorState {
  return state.update({ changes: { from: 0, to: state.doc.length, insert: text } }).state;
}

/* ── Deleting for good ─────────────────────────────────── */

export async function deleteTrashed(id: string): Promise<void> {
  try {
    await deleteTrash(id);
    forgetEntry(id);
  } catch {
    toast('error', t('Die Notiz ließ sich nicht löschen.'));
  }
}

/**
 * Empties the trash after a plain question. Destructive, so no joke and no
 * Nyu, and the safe answer is the last one, where Escape lands.
 */
export async function emptyTrashAsked(): Promise<void> {
  await refreshTrash();
  if (trash.length === 0) return;
  const answer = await ask(
    t('Papierkorb leeren?'),
    trash.length === 1
      ? t('Eine Notiz wird endgültig gelöscht. Das lässt sich nicht rückgängig machen.')
      : t('{count} Notizen werden endgültig gelöscht. Das lässt sich nicht rückgängig machen.', {
          count: trash.length,
        }),
    [
      { id: 'empty', label: t('Endgültig löschen'), tone: 'danger' },
      { id: 'cancel', label: t('Abbrechen'), tone: 'quiet' },
    ],
  );
  if (answer !== 'empty') return;
  await emptyTrashNow();
}

/**
 * Empties the trash without asking. Only for a caller that has just asked in
 * its own way — the trash view confirms in place, inside the sidebar.
 */
export async function emptyTrashNow(): Promise<void> {
  try {
    await emptyTrashOnDisk();
  } catch {
    toast('error', t('Der Papierkorb ließ sich nicht vollständig leeren.'));
  }
  for (const entry of trash) closedTabs.forgetTrash(entry.id);
  await refreshTrash();
}

/**
 * The whole text of one entry, for reading it in the trash view without
 * bringing it back. `null` when it is gone — swept, or restored elsewhere.
 */
export async function peekTrashed(id: string): Promise<string | null> {
  try {
    const entry = await readTrash(id);
    if (!entry) forgetEntry(id);
    return entry ? entry.text : null;
  } catch {
    return null;
  }
}

/* ── Untitled notes name themselves, and find their language ── */

/** After the typing stops, not on every key: a tab label that flickers is noise. */
const TITLE_DELAY_MS = 600;

const titleTimers = new Map<DocId, number>();

function scheduleTitle(id: DocId) {
  const meta = getMeta(id);
  if (!meta || !isNote(meta)) return;
  window.clearTimeout(titleTimers.get(id));
  titleTimers.set(
    id,
    window.setTimeout(() => {
      titleTimers.delete(id);
      applyNoteTitle(id);
      applyNoteLanguage(id);
    }, TITLE_DELAY_MS),
  );
}

/**
 * Names an untitled note after its first line, or back to `Neu n` once that
 * line is gone. A document with a file keeps its file name.
 */
export function applyNoteTitle(id: DocId): void {
  const doc = getDoc(id);
  if (!doc || !isNote(doc.meta)) return;
  const fallback = doc.meta.untitled === null ? doc.meta.name : untitledName(doc.meta.untitled);
  const name = noteTitle(doc.state.doc.sliceString(0, 4_000)) ?? fallback;
  if (name !== doc.meta.name) patchMeta(id, { name });
}

/**
 * Makes an untitled note Markdown once it looks like Markdown — and plain
 * again once it clearly does not — so the preview, the task boxes and the
 * outline work in a quick note without picking a language first. A language
 * picked by hand always wins, and a note with a file goes by its name. On the
 * title's timer, so it costs one scan of the note's start per typing pause.
 */
export function applyNoteLanguage(id: DocId): void {
  const doc = getDoc(id);
  if (!doc || !isNote(doc.meta) || doc.meta.languageOverride) return;
  const detected =
    detectNoteLanguage(doc.state.doc.sliceString(0, 8_000), doc.meta.detectedLanguage ?? null) ??
    undefined;
  if (detected === doc.meta.detectedLanguage) return;
  patchMeta(id, { detectedLanguage: detected });
  void applyDocLanguage(id);
}

/** Starts the title timer and loads the trash listing. Returns the teardown. */
export function startNotebook(): () => void {
  const stop = subscribeText(scheduleTitle);
  void refreshTrash();
  return () => {
    stop();
    for (const timer of titleTimers.values()) window.clearTimeout(timer);
    titleTimers.clear();
  };
}
