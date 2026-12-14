/**
 * Plugins → Befehl ausführen: the commands kept under a name.
 *
 * A module of its own, importing nothing from the app, because the plugin
 * reads this list while `editor/setup.ts` is still being evaluated — and
 * `lib/run-command.ts` sits in the middle of that import cycle.
 */

import { useSyncExternalStore } from 'react';
import type { RunShell } from './api';

export type CommandDraft = { command: string; shell: RunShell; saveFirst: boolean };
export type SavedCommand = CommandDraft & { id: string; name: string };

export function isWindows(): boolean {
  return typeof navigator !== 'undefined' && /Windows/.test(navigator.userAgent);
}

export function defaultShell(): RunShell {
  return isWindows() ? 'cmd' : 'sh';
}

/* ── Saved commands ────────────────────────────────────── */

const KEY = 'uwunotes.run-commands';
const SHELLS: readonly RunShell[] = ['sh', 'cmd', 'powershell'];

/** Whatever is stored, reduced to entries that can run. Anything else is dropped. */
export function parseSaved(raw: string | null): SavedCommand[] {
  try {
    const parsed: unknown = raw ? JSON.parse(raw) : [];
    if (!Array.isArray(parsed)) return [];
    return parsed.flatMap((entry: unknown): SavedCommand[] => {
      if (typeof entry !== 'object' || entry === null) return [];
      const { id, name, command, shell, saveFirst } = entry as Record<string, unknown>;
      if (typeof id !== 'string' || typeof name !== 'string' || typeof command !== 'string') {
        return [];
      }
      return [
        {
          id,
          name,
          command,
          shell: SHELLS.includes(shell as RunShell) ? (shell as RunShell) : defaultShell(),
          saveFirst: saveFirst === true,
        },
      ];
    });
  } catch {
    return [];
  }
}

function load(): SavedCommand[] {
  try {
    return parseSaved(window.localStorage.getItem(KEY));
  } catch {
    return [];
  }
}

let saved: SavedCommand[] = load();
const savedListeners = new Set<() => void>();

function commitSaved(next: SavedCommand[]) {
  saved = next;
  try {
    window.localStorage.setItem(KEY, JSON.stringify(saved));
  } catch {
    // Private storage can refuse; the list still holds for this run.
  }
  for (const listener of savedListeners) listener();
}

export function savedCommands(): SavedCommand[] {
  return saved;
}

export function subscribeSaved(listener: () => void): () => void {
  savedListeners.add(listener);
  return () => savedListeners.delete(listener);
}

export function useSavedCommands(): SavedCommand[] {
  return useSyncExternalStore(subscribeSaved, savedCommands);
}

/** Saving under a name that exists replaces that entry, keeping its id and place. */
export function saveCommand(name: string, draft: CommandDraft): SavedCommand {
  const clean = name.trim();
  const existing = saved.find((entry) => entry.name.toLowerCase() === clean.toLowerCase());
  const entry: SavedCommand = {
    ...draft,
    name: clean,
    id: existing?.id ?? Date.now().toString(36) + Math.random().toString(36).slice(2, 6),
  };
  commitSaved(
    existing ? saved.map((known) => (known === existing ? entry : known)) : [...saved, entry],
  );
  return entry;
}

export function deleteCommand(id: string): void {
  commitSaved(saved.filter((entry) => entry.id !== id));
}
