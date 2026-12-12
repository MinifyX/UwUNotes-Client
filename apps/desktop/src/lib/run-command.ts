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
import { defaultShell, type CommandDraft } from './saved-commands';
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

/** What the panel keeps: the last five megabytes (in UTF-16 units, close enough). */
export const OUTPUT_LIMIT = 5 * 1024 * 1024;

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
  chunks: OutputChunk[];
  /** Older output was dropped to stay under {@link OUTPUT_LIMIT}. */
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
let counter = 0;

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
 * `incoming` added to `chunks`, neighbours of the same stream merged, the
 * oldest text cut once the total passes `limit`.
 */
export function appendOutput(
  chunks: readonly OutputChunk[],
  incoming: readonly OutputChunk[],
  limit: number,
): { chunks: OutputChunk[]; dropped: boolean } {
  const next = chunks.map((chunk) => ({ ...chunk }));
  for (const chunk of incoming) {
    if (!chunk.text) continue;
    const last = next[next.length - 1];
    if (last && last.stream === chunk.stream) last.text += chunk.text;
    else next.push({ ...chunk });
  }
  let size = next.reduce((sum, chunk) => sum + chunk.text.length, 0);
  let dropped = false;
  while (size > limit && next.length > 0) {
    dropped = true;
    const first = next[0]!;
    const excess = size - limit;
    if (first.text.length <= excess) {
      size -= first.text.length;
      next.shift();
    } else {
      first.text = first.text.slice(excess);
      size -= excess;
    }
  }
  return { chunks: next, dropped };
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
  const selection = selectedText();
  if (next.shell === 'cmd' && /[\r\n]/.test(selection) && next.command.includes('{auswahl}')) {
    toast('error', t('cmd kann keine Auswahl mit Zeilenumbrüchen übergeben. PowerShell kann das.'));
    return;
  }

  if (current && output.running) void cancelShellCommand(current).catch(() => undefined);
  counter += 1;
  const id = `run-${counter}`;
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
