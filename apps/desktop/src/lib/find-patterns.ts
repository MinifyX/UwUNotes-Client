/**
 * Ready-made, recent and saved search patterns for the find bar's
 * „Vorlagen“ menu.
 *
 * Recent ones are remembered automatically (the last {@link HISTORY_CAP}
 * searches somebody actually ran), saved ones are kept with a name until they
 * are removed — the find bar's answer to Notepad++ macros for the one
 * replacement that comes back every week. Both live in localStorage: they are
 * one person's habits on one machine, not settings worth syncing.
 */

import { useSyncExternalStore } from 'react';
import { N_ } from './i18n';

export type FindPattern = {
  name: string;
  query: string;
  replacement: string;
  regex: boolean;
};

export const BUILTIN_PATTERNS: readonly FindPattern[] = [
  {
    name: N_('Cisco: Interface-Namen kürzen (GigabitEthernet → Gi)'),
    query: 'GigabitEthernet{Zahl}/{Zahl}/{Zahl}',
    replacement: 'Gi{1}/{2}/{3}',
    regex: false,
  },
  {
    name: N_('Cisco: VLAN-Nummern um 10 erhöhen'),
    query: 'vlan {Zahl}',
    replacement: 'vlan {1+10}',
    regex: false,
  },
  {
    name: N_('Cisco: alle IP-Adressen finden'),
    query: '{IP}',
    replacement: '{1}',
    regex: false,
  },
  {
    name: N_('Leerzeichen am Zeilenende entfernen'),
    query: '{Leerzeichen}{Zeilenende}',
    replacement: '',
    regex: false,
  },
  {
    name: N_('Leere Zeilen löschen'),
    query: '{Leere Zeile}',
    replacement: '',
    regex: false,
  },
  {
    name: N_('Datum 2026-12-31 → 31.12.2026'),
    query: '{Zahl:4}-{Zahl:2}-{Zahl:2}',
    replacement: '{3}.{2}.{1}',
    regex: false,
  },
  {
    name: N_('Log: nur Fehler-Zeilen finden'),
    query: '{Zeilenanfang}{Irgendwas}{Eins von:ERROR|FATAL}{Irgendwas}{Zeilenende}',
    replacement: '{1}{2}{3}',
    regex: false,
  },
  {
    name: N_('JSON: Wert eines Schlüssels ändern'),
    query: '"port": {Zahl}',
    replacement: '"port": 8443',
    regex: false,
  },
  {
    name: N_('Zeilen durchnummerieren'),
    query: '{Zeilenanfang}',
    replacement: '{Nr}. ',
    regex: false,
  },
  {
    name: N_('„Nachname, Vorname“ → „Vorname Nachname“'),
    query: '{Wort}, {Wort}',
    replacement: '{2} {1}',
    regex: false,
  },
];

const HISTORY_KEY = 'uwunotes.find.history';
const SAVED_KEY = 'uwunotes.find.saved';
export const HISTORY_CAP = 15;

type Store = { history: readonly FindPattern[]; saved: readonly FindPattern[] };

function read(key: string): FindPattern[] {
  try {
    const raw: unknown = JSON.parse(window.localStorage.getItem(key) ?? '[]');
    if (!Array.isArray(raw)) return [];
    return raw.filter(
      (entry): entry is FindPattern =>
        typeof entry === 'object' &&
        entry !== null &&
        typeof entry.name === 'string' &&
        typeof entry.query === 'string' &&
        typeof entry.replacement === 'string' &&
        typeof entry.regex === 'boolean',
    );
  } catch {
    return [];
  }
}

function write(key: string, list: readonly FindPattern[]): void {
  try {
    window.localStorage.setItem(key, JSON.stringify(list));
  } catch {
    // Full or switched off: the list lives until the app closes.
  }
}

let store: Store = { history: read(HISTORY_KEY), saved: read(SAVED_KEY) };
const listeners = new Set<() => void>();

function commit(next: Store) {
  store = next;
  for (const listener of listeners) listener();
}

export function usePatterns(): Store {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => store,
  );
}

const same = (a: FindPattern, b: FindPattern) =>
  a.query === b.query && a.replacement === b.replacement && a.regex === b.regex;

/** Puts a search on top of the recent list. Called when it is run, not while typing. */
export function remember(pattern: Omit<FindPattern, 'name'>): void {
  if (!pattern.query) return;
  const entry = { ...pattern, name: pattern.query };
  if (same(store.history[0] ?? { ...entry, query: '' }, entry)) return;
  const history = [entry, ...store.history.filter((old) => !same(old, entry))].slice(
    0,
    HISTORY_CAP,
  );
  write(HISTORY_KEY, history);
  commit({ ...store, history });
}

export function savePattern(pattern: FindPattern): void {
  const saved = [...store.saved.filter((old) => old.name !== pattern.name), pattern];
  write(SAVED_KEY, saved);
  commit({ ...store, saved });
}

export function removeSaved(name: string): void {
  const saved = store.saved.filter((old) => old.name !== name);
  write(SAVED_KEY, saved);
  commit({ ...store, saved });
}
