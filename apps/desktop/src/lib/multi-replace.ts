/**
 * Mehrfach-Ersetzen: a list of "find → replace with" rows applied in one go,
 * like Notepad++'s MultiReplace.
 *
 * Rows run top to bottom, each on the result of the one before — so `a → b`
 * followed by `b → c` turns an `a` into a `c`, the way a list of edits reads.
 * Every row is folded into one `ChangeSet` per document and dispatched once,
 * so one Ctrl+Z undoes the whole list in that document.
 *
 * The matching is `lib/find.ts`'s: {@link compileRule} is the one place a row
 * turns into a search, so a new way of writing a pattern is added there and
 * nowhere else. This module draws nothing; `components/MultiReplaceDialog.tsx`
 * does.
 */

import { ChangeSet, EditorState, type ChangeSpec } from '@codemirror/state';
import type { EditorView } from '@codemirror/view';
import { allDocs, getDoc, setDocState, type DocId } from './documents';
import { compileSearch, expandDollars, REPLACE_CAP } from './find';
import { expandReplacement, parseReplacement } from './simple-pattern';
import { t } from './i18n';
import { toast } from './toast';
import { allViews } from './views';
import { activeDocId } from './workspace';

export type Rule = {
  enabled: boolean;
  find: string;
  replace: string;
  caseSensitive: boolean;
  wholeWord: boolean;
  regex: boolean;
};

export type Scope = 'document' | 'selection' | 'all';

export function emptyRule(): Rule {
  return {
    enabled: true,
    find: '',
    replace: '',
    caseSensitive: false,
    wholeWord: false,
    regex: false,
  };
}

/**
 * The one place a row becomes a search. Without `regex` a row is the find
 * bar's simple notation: plain text, or blocks such as `{Zahl}`.
 */
export function compileRule(rule: Rule) {
  return compileSearch({
    query: rule.find,
    regex: rule.regex,
    caseSensitive: rule.caseSensitive,
    wholeWord: rule.wholeWord,
  });
}

type Range = { from: number; to: number };

export type RuleRun = {
  changes: ChangeSet;
  /** Matches per row; `null` for a row that is off or empty. */
  counts: (number | null)[];
  total: number;
  /** More than {@link REPLACE_CAP} changes: nothing may be applied. */
  capped: boolean;
};

/**
 * Runs the rows over `ranges` of `state` without touching any editor.
 * Rows with an unusable pattern count as `null`; callers check
 * {@link ruleErrors} before applying.
 */
export function runRules(state: EditorState, rules: readonly Rule[], ranges: Range[]): RuleRun {
  // Later rows search a bare state, not `state.update()`: that would reparse
  // the language and grow the history once per row, on every preview. Only
  // the word characters matter to a search, and the find bar takes them at
  // the cursor too.
  const wordChars = state.languageDataAt<string>('wordChars', state.selection.main.head).join('');
  const bare = EditorState.languageData.of(() => [{ wordChars }]);
  let current = EditorState.create({ doc: state.doc, extensions: bare });
  let changes = ChangeSet.empty(state.doc.length);
  let total = 0;
  const counts: (number | null)[] = [];

  for (const rule of rules) {
    const { query } = rule.enabled ? compileRule(rule) : { query: null };
    if (!query) {
      counts.push(null);
      continue;
    }
    const specs: ChangeSpec[] = [];
    const replacement = replacerFor(rule, current);
    for (const range of ranges) {
      // Typed as plain offsets; a regex cursor also hands out its match.
      const cursor = query.getCursor(current, range.from, range.to) as Iterator<{
        from: number;
        to: number;
        match?: RegExpExecArray;
      }>;
      for (let step = cursor.next(); !step.done; step = cursor.next()) {
        if (total + specs.length >= REPLACE_CAP) {
          return { changes, counts: [...counts, specs.length], total, capped: true };
        }
        const hit = step.value;
        specs.push({
          from: hit.from,
          to: hit.to,
          insert: replacement(hit, specs.length),
        });
      }
    }
    counts.push(specs.length);
    total += specs.length;
    if (specs.length === 0) continue;
    const step = ChangeSet.of(specs, current.doc.length);
    current = EditorState.create({ doc: step.apply(current.doc), extensions: bare });
    changes = changes.compose(step);
    ranges = ranges.map((range) => ({
      from: step.mapPos(range.from, -1),
      to: step.mapPos(range.to, 1),
    }));
  }
  return { changes, counts, total, capped: false };
}

type RuleHit = { from: number; to: number; match?: RegExpExecArray };

/** What a row puts in place of a hit, the same way the find bar would. */
function replacerFor(rule: Rule, state: EditorState): (hit: RuleHit, index: number) => string {
  if (rule.regex)
    return (hit) => (hit.match ? expandDollars(rule.replace, hit.match) : rule.replace);
  let pieces: ReturnType<typeof parseReplacement> | null = null;
  return (hit, index) => {
    const match = hit.match ?? [state.sliceDoc(hit.from, hit.to)];
    // Groups are the same for every hit of one row, so parse once.
    pieces ??= parseReplacement(rule.replace, match.length - 1);
    return expandReplacement(pieces, match, index, false);
  };
}

/** Why each row cannot be used, or `null`. Off and empty rows are fine. */
export function ruleErrors(rules: readonly Rule[]): (string | null)[] {
  return rules.map((rule) => (rule.enabled && rule.find ? compileRule(rule).error : null));
}

/* ── Where the rows run ────────────────────────────────── */

type Target = { id: DocId; state: EditorState; view: EditorView | undefined; ranges: Range[] };

function mountedView(state: EditorState): EditorView | undefined {
  // Same rule as `lib/find.ts`: only a view showing exactly the stored state.
  return allViews().find((view) => view.state === state);
}

/** The documents a scope reaches, or `null` with the reason already shown. */
function targets(scope: Scope, quiet: boolean): Target[] | null {
  if (scope === 'all') {
    return allDocs()
      .filter((doc) => !doc.state.readOnly)
      .map((doc) => ({
        id: doc.meta.id,
        state: doc.state,
        view: mountedView(doc.state),
        ranges: [{ from: 0, to: doc.state.doc.length }],
      }));
  }
  const id = activeDocId();
  const doc = id ? getDoc(id) : undefined;
  if (!id || !doc || doc.state.readOnly) return [];
  const state = doc.state;
  if (scope === 'document') {
    return [{ id, state, view: mountedView(state), ranges: [{ from: 0, to: state.doc.length }] }];
  }
  const ranges = state.selection.ranges.filter((range) => !range.empty);
  if (ranges.length === 0) {
    if (!quiet) toast('info', t('Für „nur in Auswahl“ zuerst Text markieren.'));
    return null;
  }
  return [
    {
      id,
      state,
      view: mountedView(state),
      ranges: ranges.map(({ from, to }) => ({ from, to })),
    },
  ];
}

export type Preview = {
  counts: (number | null)[];
  total: number;
  capped: boolean;
  docs: number;
  /** Scope is the selection, but nothing is selected. */
  noSelection: boolean;
};

/** Matches per row across the scope, for the dialog to show before anything changes. */
export function previewRules(rules: readonly Rule[], scope: Scope): Preview {
  const counts: (number | null)[] = rules.map(() => null);
  let total = 0;
  let capped = false;
  let docs = 0;
  const reached = targets(scope, true);
  for (const target of reached ?? []) {
    const run = runRules(target.state, rules, target.ranges);
    run.counts.forEach((count, index) => {
      if (count !== null) counts[index] = (counts[index] ?? 0) + count;
    });
    total += run.total;
    capped ||= run.capped;
    if (run.total > 0) docs += 1;
  }
  return { counts, total, capped, docs, noSelection: reached === null };
}

/**
 * Applies the rows: one transaction per document, so one undo step each.
 * All or nothing — every document is worked out before the first is changed.
 * Returns the number of replacements made.
 */
export function applyRules(rules: readonly Rule[], scope: Scope): number {
  const problem = ruleErrors(rules).find((error) => error !== null);
  if (problem) {
    toast('error', problem);
    return 0;
  }
  const reached = targets(scope, false);
  if (!reached) return 0;

  const planned: { target: Target; run: RuleRun }[] = [];
  let total = 0;
  for (const target of reached) {
    const run = runRules(target.state, rules, target.ranges);
    if (run.capped || total + run.total > REPLACE_CAP) {
      toast(
        'error',
        t('Mehr als {count} Treffer — bitte die Suche eingrenzen.', { count: REPLACE_CAP }),
      );
      return 0;
    }
    if (run.total > 0) planned.push({ target, run });
    total += run.total;
  }
  if (total === 0) {
    toast('info', t('Nichts zu ersetzen.'));
    return 0;
  }

  for (const { target, run } of planned) {
    const spec = { changes: run.changes, userEvent: 'input.replace.all' };
    if (target.view) {
      target.view.dispatch(spec);
      setDocState(target.id, target.view.state);
    } else {
      setDocState(target.id, target.state.update(spec).state);
    }
  }
  toast(
    'success',
    planned.length > 1
      ? t('{count} Ersetzungen in {docs} Dateien.', { count: total, docs: planned.length })
      : t('{count} Ersetzungen.', { count: total }),
  );
  return total;
}

/* ── The working list and saved lists ──────────────────── */

const KEY = 'uwunotes.multiReplace';
const MAX_RULES = 500;
const MAX_LISTS = 200;

/** The rows the dialog shows. Kept here so closing the dialog does not lose them. */
let working: Rule[] = [emptyRule()];

export function workingRules(): Rule[] {
  return working;
}

export function setWorkingRules(rules: Rule[]): void {
  working = rules;
}

/** One row from storage or an imported file, or `null` when it is not one. */
function sanitizeRule(raw: unknown): Rule | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const record = raw as Record<string, unknown>;
  if (typeof record.find !== 'string') return null;
  return {
    enabled: record.enabled !== false,
    find: record.find,
    replace: typeof record.replace === 'string' ? record.replace : '',
    caseSensitive: record.caseSensitive === true,
    wholeWord: record.wholeWord === true,
    regex: record.regex === true,
  };
}

function sanitizeRules(raw: unknown): Rule[] {
  if (!Array.isArray(raw)) return [];
  return raw
    .slice(0, MAX_RULES)
    .map(sanitizeRule)
    .filter((rule): rule is Rule => rule !== null);
}

/** Saved lists by name. Treated as hostile, like every other store. */
export function savedLists(): Record<string, Rule[]> {
  try {
    const parsed: unknown = JSON.parse(window.localStorage.getItem(KEY) ?? '{}');
    if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) return {};
    // No prototype: a list called `constructor` or `__proto__` is just a name.
    const clean: Record<string, Rule[]> = Object.create(null);
    for (const [name, rules] of Object.entries(parsed).slice(0, MAX_LISTS)) {
      const sane = sanitizeRules(rules);
      if (name.trim() && sane.length > 0) clean[name] = sane;
    }
    return clean;
  } catch {
    return {};
  }
}

function storeLists(lists: Record<string, Rule[]>): void {
  try {
    window.localStorage.setItem(KEY, JSON.stringify(lists));
  } catch {
    toast('error', t('Die Liste ließ sich nicht speichern.'));
  }
}

export function saveList(name: string, rules: Rule[]): void {
  storeLists({ ...savedLists(), [name.trim()]: rules });
}

export function deleteList(name: string): void {
  const lists = savedLists();
  delete lists[name];
  storeLists(lists);
}

/* ── Import and export ─────────────────────────────────── */

/** Columns written to CSV, in order. */
const CSV_COLUMNS = ['enabled', 'find', 'replace', 'caseSensitive', 'wholeWord', 'regex'] as const;

/** Header names read from CSV, lower-cased. Notepad++'s MultiReplace names included. */
const CSV_ALIASES: Record<string, keyof Rule> = {
  enabled: 'enabled',
  selected: 'enabled',
  find: 'find',
  replace: 'replace',
  casesensitive: 'caseSensitive',
  matchcase: 'caseSensitive',
  wholeword: 'wholeWord',
  regex: 'regex',
};

export function rulesToJson(rules: readonly Rule[]): string {
  return `${JSON.stringify(rules, null, 2)}\n`;
}

function csvField(value: string): string {
  return /[",\r\n]/.test(value) ? `"${value.replace(/"/g, '""')}"` : value;
}

export function rulesToCsv(rules: readonly Rule[]): string {
  const lines = [CSV_COLUMNS.join(',')];
  for (const rule of rules) {
    lines.push(
      CSV_COLUMNS.map((column) => {
        const value = rule[column];
        return typeof value === 'boolean' ? (value ? '1' : '0') : csvField(value);
      }).join(','),
    );
  }
  return `${lines.join('\r\n')}\r\n`;
}

/** RFC 4180: quoted fields may hold commas, quotes (doubled) and line breaks. */
export function parseCsv(text: string): string[][] {
  const rows: string[][] = [];
  let row: string[] = [];
  let field = '';
  let quoted = false;
  for (let i = 0; i < text.length; i += 1) {
    const char = text[i];
    if (quoted) {
      if (char === '"' && text[i + 1] === '"') {
        field += '"';
        i += 1;
      } else if (char === '"') quoted = false;
      else field += char;
    } else if (char === '"') quoted = true;
    else if (char === ',') {
      row.push(field);
      field = '';
    } else if (char === '\n' || char === '\r') {
      if (char === '\r' && text[i + 1] === '\n') i += 1;
      row.push(field);
      rows.push(row);
      row = [];
      field = '';
    } else field += char;
  }
  if (field || row.length > 0) {
    row.push(field);
    rows.push(row);
  }
  return rows.filter((cells) => cells.some((cell) => cell !== ''));
}

/**
 * Rows from an imported file: a JSON array of rows (or `{ "rules": [...] }`),
 * else CSV with a header line. Throws a sentence when it is neither.
 */
export function parseRules(text: string): Rule[] {
  const trimmed = text.replace(/^﻿/, '').trim();
  if (trimmed.startsWith('[') || trimmed.startsWith('{')) {
    let parsed: unknown;
    try {
      parsed = JSON.parse(trimmed);
    } catch {
      throw new Error(t('Die Datei ist kein gültiges JSON.'));
    }
    const list =
      typeof parsed === 'object' && parsed !== null && !Array.isArray(parsed)
        ? (parsed as { rules?: unknown }).rules
        : parsed;
    const rules = sanitizeRules(list);
    if (rules.length === 0) throw new Error(t('In der Datei steht keine Ersetzung.'));
    return rules;
  }

  const [header, ...body] = parseCsv(trimmed);
  const columns = (header ?? []).map((name) => CSV_ALIASES[name.trim().toLowerCase()]);
  if (!columns.includes('find')) {
    throw new Error(t('Der CSV-Datei fehlt die Spalte „find“.'));
  }
  const flag = (value: string) => /^(1|true|ja|yes|x)$/i.test(value.trim());
  const rules = body.slice(0, MAX_RULES).map((cells) => {
    const rule = emptyRule();
    columns.forEach((column, index) => {
      const cell = cells[index] ?? '';
      if (column === 'find' || column === 'replace') rule[column] = cell;
      else if (column) rule[column] = flag(cell);
    });
    return rule;
  });
  if (rules.length === 0) throw new Error(t('In der Datei steht keine Ersetzung.'));
  return rules;
}
