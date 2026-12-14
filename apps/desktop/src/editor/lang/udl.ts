/**
 * Notepad++ "User Defined Languages" (UDL 2.0 files) as stream languages.
 *
 * A UDL is a flat list of words and markers, which is exactly what a
 * `StreamParser` colours well: comments, delimited strings, numbers, eight
 * keyword groups and operators. Folding, nesting and the UDL's own colours are
 * left out on purpose — the active editor theme paints the tokens, so an
 * imported language looks like the rest of the app instead of like 2009.
 *
 * Specs are plain data so they can be stored as JSON and rebuilt at start-up;
 * `editor/languages.ts` turns the stored ones into picker entries.
 */

import { StreamLanguage, type StreamParser } from '@codemirror/language';

export type UdlSpec = {
  /** `udl-…`, stable: it is what a tab's language override stores. */
  id: string;
  name: string;
  extensions: string[];
  caseIgnored: boolean;
  lineComments: string[];
  blockComments: [open: string, close: string][];
  delimiters: { open: string; close: string; escape: string }[];
  operators: string[];
  keywords: { words: string[]; prefix: boolean; token: string }[];
};

/** Keywords1…8 onto the theme's syntax colours, so the groups stay apart. */
const GROUP_TOKENS = [
  'keyword',
  'typeName',
  'atom',
  'variableName',
  'propertyName',
  'attributeName',
  'tagName',
  'meta',
] as const;

const MAX_WORDS = 20_000;

function idFor(name: string): string {
  return `udl-${name
    .toLowerCase()
    .replace(/\+/g, 'p')
    .replace(/#/g, 'sharp')
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-|-$/g, '')}`;
}

/** UDL marker lists: `00// 00# 01 02 03/* 04*\/`, a two-digit slot per entry. */
function slots(text: string): Map<number, string[]> {
  const out = new Map<number, string[]>();
  for (const token of text.split(/\s+/)) {
    const match = /^(\d\d)(.*)$/.exec(token);
    if (!match) continue;
    const value = match[2] ?? '';
    // `((EOL))` / `((EOF))` say "until the line ends", which is the default anyway.
    if (!value || /^\(\(.*\)\)$/.test(value)) continue;
    const slot = Number(match[1]);
    out.set(slot, [...(out.get(slot) ?? []), value]);
  }
  return out;
}

/** Every `<UserLang>` in one file; a `userDefineLang.xml` may hold several. */
export function parseUdl(xml: string): UdlSpec[] {
  const doc = new DOMParser().parseFromString(xml, 'application/xml');
  if (doc.getElementsByTagName('parsererror').length > 0) return [];
  const specs: UdlSpec[] = [];
  for (const lang of Array.from(doc.getElementsByTagName('UserLang'))) {
    const name = (lang.getAttribute('name') ?? '').trim().slice(0, 60);
    if (!name) continue;
    const list = (key: string) =>
      Array.from(lang.getElementsByTagName('Keywords')).find(
        (node) => node.getAttribute('name') === key,
      )?.textContent ?? '';
    const prefix = lang.getElementsByTagName('Prefix')[0];
    const global = lang.getElementsByTagName('Global')[0];

    const comments = slots(list('Comments'));
    const closeBlock = comments.get(4) ?? [];
    const delimiterSlots = slots(list('Delimiters'));
    const delimiters: UdlSpec['delimiters'] = [];
    for (let index = 0; index < 8; index += 1) {
      const open = delimiterSlots.get(index * 3)?.[0];
      if (!open) continue;
      delimiters.push({
        open,
        escape: delimiterSlots.get(index * 3 + 1)?.[0] ?? '',
        close: delimiterSlots.get(index * 3 + 2)?.[0] ?? '',
      });
    }

    specs.push({
      id: idFor(name),
      name,
      extensions: (lang.getAttribute('ext') ?? '')
        .split(/\s+/)
        .map((ext) => ext.replace(/^\./, '').toLowerCase())
        .filter(Boolean),
      caseIgnored: global?.getAttribute('caseIgnored') === 'yes',
      lineComments: comments.get(0) ?? [],
      blockComments: (comments.get(3) ?? []).map((open, index): [string, string] => [
        open,
        closeBlock[index] ?? closeBlock[0] ?? '',
      ]),
      delimiters,
      operators: list('Operators1').split(/\s+/).filter(Boolean),
      keywords: GROUP_TOKENS.map((token, index) => ({
        token,
        prefix: prefix?.getAttribute(`Keywords${index + 1}`) === 'yes',
        words: list(`Keywords${index + 1}`)
          .split(/\s+/)
          .filter(Boolean)
          .slice(0, MAX_WORDS),
      })).filter((group) => group.words.length > 0),
    });
  }
  return specs;
}

type State = {
  /** Index into `blockComments`, or -1. */
  block: number;
  /** Index into `delimiters`, or -1. */
  string: number;
};

const NUMBER = /^(?:0x[0-9a-f]+|\d+(?:\.\d+)?)$/i;

export function udlParser(spec: UdlSpec): StreamParser<State> {
  const fold = (text: string) => (spec.caseIgnored ? text.toLowerCase() : text);
  const exact = spec.keywords.map((group) =>
    group.prefix ? null : new Set(group.words.map(fold)),
  );
  const prefixes = spec.keywords.map((group) => (group.prefix ? group.words.map(fold) : null));
  // Longest first, so `<=` wins over `<`.
  const operators = [...spec.operators].sort((a, b) => b.length - a.length);
  const isWordStart = (stream: { string: string; pos: number }) =>
    stream.pos === 0 || !/[\w-]/.test(stream.string[stream.pos - 1] ?? '');

  const parser: StreamParser<State> = {
    name: spec.id,
    startState: () => ({ block: -1, string: -1 }),
    copyState: (state) => ({ ...state }),

    token(stream, state) {
      if (state.block >= 0) {
        const close = spec.blockComments[state.block]?.[1] ?? '';
        while (!stream.eol()) {
          if (close && stream.match(close, true, spec.caseIgnored)) {
            state.block = -1;
            break;
          }
          stream.next();
        }
        return 'comment';
      }

      if (state.string >= 0) {
        const delimiter = spec.delimiters[state.string];
        if (!delimiter?.close) {
          // No closing marker: the delimiter runs to the end of the line.
          stream.skipToEnd();
          state.string = -1;
          return 'string';
        }
        while (!stream.eol()) {
          if (delimiter.escape && stream.match(delimiter.escape)) {
            stream.next();
            continue;
          }
          if (stream.match(delimiter.close)) {
            state.string = -1;
            break;
          }
          stream.next();
        }
        return 'string';
      }

      if (stream.eatSpace()) return null;

      // Alphabetic markers (`remark`, `REM`) only count where a word starts.
      const markerHere = (marker: string) =>
        (!/^\w/.test(marker) || isWordStart(stream)) &&
        stream.match(marker, true, spec.caseIgnored);

      if (spec.lineComments.some(markerHere)) {
        stream.skipToEnd();
        return 'comment';
      }
      const block = spec.blockComments.findIndex(([open]) => markerHere(open));
      // Opened: carry on in the same call, so `"a b"` is one token, not two.
      if (block >= 0) {
        state.block = block;
        return parser.token(stream, state);
      }
      const string = spec.delimiters.findIndex(({ open }) => markerHere(open));
      if (string >= 0) {
        state.string = string;
        return parser.token(stream, state);
      }

      const word = stream.match(/^[\w-]+/) as RegExpMatchArray | null;
      if (word) {
        const text = fold(word[0]);
        if (NUMBER.test(text)) return 'number';
        for (let index = 0; index < spec.keywords.length; index += 1) {
          if (exact[index]?.has(text)) return spec.keywords[index]!.token;
          if (prefixes[index]?.some((start) => text.startsWith(start))) {
            return spec.keywords[index]!.token;
          }
        }
        return null;
      }

      if (operators.some((operator) => stream.match(operator))) return 'operator';
      stream.next();
      return null;
    },

    languageData: {
      commentTokens: {
        ...(spec.lineComments[0] ? { line: spec.lineComments[0] } : {}),
        ...(spec.blockComments[0]?.[1]
          ? { block: { open: spec.blockComments[0][0], close: spec.blockComments[0][1] } }
          : {}),
      },
    },
  };
  return parser;
}

export function udlLanguage(spec: UdlSpec) {
  return StreamLanguage.define(udlParser(spec));
}

/* ── Storage ───────────────────────────────────────────── */

const KEY = 'uwunotes.user-languages';
const MAX_LANGUAGES = 100;

/** What was imported before, re-checked: it is JSON a person can edit. */
export function loadUdlSpecs(): UdlSpec[] {
  try {
    const raw: unknown = JSON.parse(window.localStorage.getItem(KEY) ?? '[]');
    if (!Array.isArray(raw)) return [];
    return raw.slice(0, MAX_LANGUAGES).filter(isSpec);
  } catch {
    return [];
  }
}

export function saveUdlSpecs(specs: UdlSpec[]): void {
  try {
    window.localStorage.setItem(KEY, JSON.stringify(specs.slice(0, MAX_LANGUAGES)));
  } catch {
    // Lost on restart, still there for this run.
  }
}

const strings = (value: unknown) =>
  Array.isArray(value) && value.every((entry) => typeof entry === 'string');

function isSpec(value: unknown): value is UdlSpec {
  if (typeof value !== 'object' || value === null) return false;
  const spec = value as Record<string, unknown>;
  return (
    typeof spec.id === 'string' &&
    spec.id.startsWith('udl-') &&
    typeof spec.name === 'string' &&
    strings(spec.extensions) &&
    strings(spec.lineComments) &&
    strings(spec.operators) &&
    Array.isArray(spec.blockComments) &&
    spec.blockComments.every(strings) &&
    Array.isArray(spec.delimiters) &&
    spec.delimiters.every(
      (entry: unknown) =>
        typeof entry === 'object' &&
        entry !== null &&
        ['open', 'close', 'escape'].every(
          (key) => typeof (entry as Record<string, unknown>)[key] === 'string',
        ),
    ) &&
    Array.isArray(spec.keywords) &&
    spec.keywords.every(
      (group: unknown) =>
        typeof group === 'object' &&
        group !== null &&
        strings((group as Record<string, unknown>).words) &&
        GROUP_TOKENS.includes((group as { token: never }).token),
    )
  );
}
