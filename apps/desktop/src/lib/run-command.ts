/**
 * Plugins → Befehl ausführen: the saved commands, the run in progress and what
 * it printed.
 *
 * The dialog (`components/RunCommandDialog.tsx`) and the output panel
 * (`components/OutputPanel.tsx`) only show what is here. Placeholders are
 * filled and quoted in Rust (`uwunotes-run`), so this module never builds a
 * shell line itself; it only refuses early, in German, the two cases Rust
 * would refuse in English.
 */

import { useSyncExternalStore } from 'react';
import { asApiError, cancelShellCommand, runShellCommand, type OutputChunk } from './api';
import { getDoc } from './documents';
import { saveDoc } from './files';
import { selectedText } from './hash-tool';
import { locale, t } from './i18n';
import { toast } from './toast';
import { defaultShell, isWindows, type CommandDraft } from './saved-commands';
import { activeDocId } from './workspace';

export type { CommandDraft, SavedCommand } from './saved-commands';
export {
  defaultShell,
  deleteCommand,
  isWindows,
  parseSaved,
  saveCommand,
  savedCommands,
  subscribeSaved,
  useSavedCommands,
} from './saved-commands';

/**
 * What the panel shows: the last megabyte and at most 10 000 lines. Rust keeps
 * up to five megabytes per batch; the page keeps less, because every line is a
 * line box the WebView lays out again on each batch, and a few hundred
 * thousand short lines (`yes`, a chatty build) freeze or crash it.
 */
export const OUTPUT_LIMIT = 1024 * 1024;
export const LINE_LIMIT = 10_000;
/** Pieces of the log stay this small, so a batch re-renders only the last one. */
const PIECE = 64 * 1024;

/** A piece of output on screen; `key` stays the same while the piece is shown. */
export type ShownChunk = OutputChunk & { key: number };

/** Whether the command needs the file on disk. */
export function usesFile(command: string): boolean {
  return /\{(datei|ordner|name|ext)\}/.test(command);
}

/* ── What the dialog opens with ────────────────────────── */

let draft: CommandDraft = { command: '', shell: defaultShell(), saveFirst: false };

export function lastDraft(): CommandDraft {
  return draft;
}

/* ── The run and its output ────────────────────────────── */

export type RunResult = { code: number | null; millis: number; cancelled: boolean };

export type OutputState = {
  open: boolean;
  running: boolean;
  command: string;
  chunks: ShownChunk[];
  /** Older output was dropped to stay under {@link OUTPUT_LIMIT} or {@link LINE_LIMIT}. */
  dropped: boolean;
  result: RunResult | null;
  error: string | null;
};

let output: OutputState = {
  open: false,
  running: false,
  command: '',
  chunks: [],
  dropped: false,
  result: null,
  error: null,
};
const outputListeners = new Set<() => void>();
let current: string | null = null;
let keys = 0;

function commit(next: Partial<OutputState>) {
  output = { ...output, ...next };
  for (const listener of outputListeners) listener();
}

function subscribeOutput(listener: () => void): () => void {
  outputListeners.add(listener);
  return () => outputListeners.delete(listener);
}

export function outputState(): OutputState {
  return output;
}

export function useOutput(): OutputState {
  return useSyncExternalStore(subscribeOutput, outputState);
}

/**
 * `incoming` added to `chunks`: neighbours of the same stream merged up to
 * {@link PIECE}, then the oldest text cut until at most `limit` characters and
 * `lines` line breaks are left.
 */
export function appendOutput(
  chunks: readonly ShownChunk[],
  incoming: readonly OutputChunk[],
  limit: number,
  lines = LINE_LIMIT,
): { chunks: ShownChunk[]; dropped: boolean } {
  const next = [...chunks];
  for (const chunk of incoming) {
    let text = chunk.text;
    while (text) {
      const last = next[next.length - 1];
      if (last && last.stream === chunk.stream && last.text.length < PIECE) {
        const room = PIECE - last.text.length;
        next[next.length - 1] = { ...last, text: last.text + text.slice(0, room) };
        text = text.slice(room);
      } else {
        next.push({ stream: chunk.stream, text: text.slice(0, PIECE), key: (keys += 1) });
        text = text.slice(PIECE);
      }
    }
  }

  // Walk back from the end to the oldest character that may stay.
  let size = 0;
  let breaks = 0;
  for (let index = next.length - 1; index >= 0; index -= 1) {
    const text = next[index]!.text;
    let cut = -1;
    for (let at = text.length - 1; at >= 0; at -= 1) {
      if (size + (text.length - at) > limit) {
        cut = at + 1;
        break;
      }
      if (text.charCodeAt(at) === 10 && ++breaks > lines) {
        cut = at + 1;
        break;
      }
    }
    if (cut < 0) {
      size += text.length;
      continue;
    }
    const kept = next.slice(index + 1);
    if (cut < text.length) kept.unshift({ ...next[index]!, text: text.slice(cut) });
    return { chunks: kept, dropped: true };
  }
  return { chunks: next, dropped: false };
}

/** `850 ms`, `2,4 s`, `3:05 min`. */
export function formatDuration(millis: number, lang = locale()): string {
  if (millis < 1000) return `${Math.round(millis)} ms`;
  if (millis < 60_000) {
    const seconds = (millis / 1000).toLocaleString(lang, {
      minimumFractionDigits: 1,
      maximumFractionDigits: 1,
    });
    return `${seconds} s`;
  }
  const total = Math.round(millis / 1000);
  return `${Math.floor(total / 60)}:${String(total % 60).padStart(2, '0')} min`;
}

/**
 * Runs a command for the active tab. A second run replaces the first: the old
 * one is stopped and its late output ignored.
 */
export async function runCommand(next: CommandDraft): Promise<void> {
  if (!next.command.trim()) return;
  draft = { command: next.command, shell: next.shell, saveFirst: next.saveFirst };
  const docId = activeDocId();
  let doc = docId ? getDoc(docId) : undefined;

  if (next.saveFirst && docId && doc?.meta.dirty) {
    if (!(await saveDoc(docId))) return;
    doc = getDoc(docId);
  }
  const path = doc?.meta.path ?? null;
  if (usesFile(next.command) && !path) {
    toast('error', t('Dieser Befehl braucht eine gespeicherte Datei.'));
    return;
  }
  // Only when it is used: a select-all in a big file is not sent along for nothing.
  const selection = next.command.includes('{auswahl}') ? selectedText() : '';
  const shell = isWindows() ? (next.shell === 'powershell' ? 'powershell' : 'cmd') : 'sh';
  if (shell === 'cmd' && /[\r\n]/.test(selection)) {
    toast('error', t('cmd kann keine Auswahl mit Zeilenumbrüchen übergeben. PowerShell kann das.'));
    return;
  }

  if (current && output.running) void cancelShellCommand(current).catch(() => undefined);
  // Unique across page reloads, so an older run's handle in Rust is never overwritten.
  const id = crypto.randomUUID();
  current = id;
  commit({
    open: true,
    running: true,
    command: next.command,
    chunks: [],
    dropped: false,
    result: null,
    error: null,
  });

  try {
    await runShellCommand(
      { id, command: next.command, shell: next.shell, path, selection },
      (event) => {
        if (current !== id) return;
        if (event.kind === 'output') {
          const merged = appendOutput(output.chunks, event.chunks, OUTPUT_LIMIT);
          commit({
            chunks: merged.chunks,
            dropped: output.dropped || event.dropped || merged.dropped,
          });
        } else {
          commit({
            running: false,
            result: { code: event.code, millis: event.millis, cancelled: event.cancelled },
          });
        }
      },
    );
  } catch (error) {
    if (current === id) commit({ running: false, error: asApiError(error).message });
  }
}

export function cancelRun(): void {
  if (current && output.running) void cancelShellCommand(current).catch(() => undefined);
}

export function clearOutput(): void {
  commit({ chunks: [], dropped: false });
}

/** Closing the panel stops what is running: output nobody can see is a process nobody watches. */
export function closeOutput(): void {
  cancelRun();
  commit({ open: false });
}
