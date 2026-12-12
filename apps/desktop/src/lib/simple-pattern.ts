/**
 * Search patterns without regular expressions.
 *
 * The user writes `GigabitEthernet{Zahl}/{Zahl}` and replaces with
 * `Gi{1}/{2}`. A `{Name}` is a building block ("Baustein"); every block that
 * stands for text gets a number, in order, and `{1}`, `{2}` … put that text back
 * in the replacement. The find bar draws the blocks as chips, but the stored
 * form is this plain string, so history, templates, macros and the
 * Mehrfach-Ersetzen list keep working with text.
 *
 * Under the hood a pattern becomes a regular expression that both engines
 * understand: CodeMirror's (JavaScript, `u` flag) for open documents and the
 * `regex` crate for find in files. That rules out look-around, which the crate
 * does not have.
 *
 * Lenient on purpose: `{` followed by anything that is not a block name is
 * just a brace, because people search JSON all day and must never have to
 * escape it.
 */

import { N_, t } from './i18n';

export type BlockId =
  | 'Zahl'
  | 'Wort'
  | 'Irgendwas'
  | 'Leerzeichen'
  | 'IP'
  | 'MAC'
  | 'Datum'
  | 'E-Mail'
  | 'Eins von'
  | 'Zeilenanfang'
  | 'Zeilenende'
  | 'Zeilenumbruch'
  | 'Leere Zeile';

export type BlockSpec = {
  id: BlockId;
  /** The chip's name; `id` is what the text form says. */
  label: string;
  /** Shown in the menu under the name. German, through `t()` where shown. */
  hint: string;
  /** How it reads in the plain-language sentence ("eine Zahl"). */
  phrase: string;
  /** Other names the parser accepts, English ones included. */
  aliases: readonly string[];
  /** Matches text the replacement can reuse, so it gets a number. */
  captures: boolean;
  /** Only works within one line; find in files searches line by line. */
  multiline?: boolean;
};

export const BLOCKS: readonly BlockSpec[] = [
  {
    id: 'Zahl',
    label: N_('Zahl'),
    hint: N_('Eine oder mehrere Ziffern, z. B. 42'),
    phrase: N_('eine Zahl'),
    aliases: ['number', 'zahlen', 'ziffer'],
    captures: true,
  },
  {
    id: 'Wort',
    label: N_('Wort'),
    hint: N_('Buchstaben, Ziffern, - und _'),
    phrase: N_('ein Wort'),
    aliases: ['word'],
    captures: true,
  },
  {
    id: 'Irgendwas',
    label: N_('Irgendwas'),
    hint: N_('Beliebiger Text innerhalb der Zeile'),
    phrase: N_('irgendwas'),
    aliases: ['anything', 'text', 'beliebig'],
    captures: true,
  },
  {
    id: 'Leerzeichen',
    label: N_('Leerzeichen'),
    hint: N_('Ein oder mehrere Leerzeichen oder Tabs'),
    phrase: N_('Leerzeichen'),
    aliases: ['space', 'spaces', 'leer'],
    captures: true,
  },
  {
    id: 'IP',
    label: N_('IP-Adresse'),
    hint: N_('IPv4-Adresse, z. B. 192.0.2.10'),
    phrase: N_('eine IP-Adresse'),
    aliases: ['ip-adresse', 'ipv4'],
    captures: true,
  },
  {
    id: 'MAC',
    label: N_('MAC-Adresse'),
    hint: N_('MAC-Adresse, auch Cisco-Schreibweise 0011.2233.4455'),
    phrase: N_('eine MAC-Adresse'),
    aliases: ['mac-adresse'],
    captures: true,
  },
  {
    id: 'Datum',
    label: N_('Datum'),
    hint: N_('2026-12-12 oder 12.12.2026'),
    phrase: N_('ein Datum'),
    aliases: ['date'],
    captures: true,
  },
  {
    id: 'E-Mail',
    label: N_('E-Mail'),
    hint: N_('E-Mail-Adresse'),
    phrase: N_('eine E-Mail-Adresse'),
    aliases: ['email', 'mail'],
    captures: true,
  },
  {
    id: 'Eins von',
    label: N_('Eins von'),
    hint: N_('Genau eins aus einer Liste, z. B. INFO, WARN, ERROR'),
    phrase: N_('eins von'),
    aliases: ['one of', 'einsvon', 'oder'],
    captures: true,
  },
  {
    id: 'Zeilenanfang',
    label: N_('Zeilenanfang'),
    hint: N_('Nur am Anfang einer Zeile'),
    phrase: N_('am Zeilenanfang'),
    aliases: ['line start', 'anfang'],
    captures: false,
  },
  {
    id: 'Zeilenende',
    label: N_('Zeilenende'),
    hint: N_('Nur am Ende einer Zeile'),
    phrase: N_('am Zeilenende'),
    aliases: ['line end', 'ende'],
    captures: false,
  },
  {
    id: 'Zeilenumbruch',
    label: N_('Neue Zeile'),
    hint: N_('Sucht über das Zeilenende hinweg in die nächste Zeile'),
    phrase: N_('ein Zeilenumbruch'),
    aliases: ['line break', 'umbruch', 'newline'],
    captures: false,
    multiline: true,
  },
  {
    id: 'Leere Zeile',
    label: N_('Leere Zeile'),
    hint: N_('Eine Zeile ohne Inhalt, samt Umbruch'),
    phrase: N_('eine leere Zeile'),
    aliases: ['empty line', 'leerzeile'],
    captures: false,
    multiline: true,
  },
];

const BY_NAME = new Map<string, BlockSpec>();
for (const spec of BLOCKS) {
  BY_NAME.set(spec.id.toLowerCase(), spec);
  for (const alias of spec.aliases) BY_NAME.set(alias, spec);
}

export function blockSpec(id: BlockId): BlockSpec {
  return BY_NAME.get(id.toLowerCase()) as BlockSpec;
}

export type TextPiece = { kind: 'text'; text: string; from: number; to: number };
export type BlockPiece = {
  kind: 'block';
  block: BlockId;
  /** `{Zahl?}`: may be missing. */
  optional: boolean;
  /** After the colon: digit count for Zahl (`3`, `2-4`), choices for Eins von (`a|b`). */
  arg: string;
  /** 1-based number for `{1}` in the replacement; 0 for blocks that match no text. */
  group: number;
  from: number;
  to: number;
};
export type Piece = TextPiece | BlockPiece;

const BLOCK_RE = /\{([^{}:?]+?)(\?)?(?::([^{}]*))?\}/g;

/** The pattern split into literal text and blocks, with their offsets. */
export function parseSimple(text: string): Piece[] {
  const pieces: Piece[] = [];
  let at = 0;
  let group = 0;
  const pushText = (to: number) => {
    if (to <= at) return;
    const last = pieces[pieces.length - 1];
    if (last?.kind === 'text') {
      last.text += text.slice(at, to);
      last.to = to;
    } else pieces.push({ kind: 'text', text: text.slice(at, to), from: at, to });
  };
  for (const found of text.matchAll(BLOCK_RE)) {
    const spec = BY_NAME.get(found[1]!.trim().toLowerCase());
    if (!spec) continue;
    const from = found.index!;
    pushText(from);
    const to = from + found[0].length;
    pieces.push({
      kind: 'block',
      block: spec.id,
      optional: found[2] === '?',
      arg: (found[3] ?? '').trim(),
      group: spec.captures ? ++group : 0,
      from,
      to,
    });
    at = to;
  }
  pushText(text.length);
  return pieces;
}

/** Writes a block back in its canonical form. */
export function blockText(block: BlockId, optional = false, arg = ''): string {
  return `{${block}${optional ? '?' : ''}${arg ? `:${arg}` : ''}}`;
}

export function hasBlocks(text: string): boolean {
  return parseSimple(text).some((piece) => piece.kind === 'block');
}

/** The numbered blocks, in order: what `{1}`, `{2}` … refer to. */
export function capturingBlocks(text: string): BlockPiece[] {
  return parseSimple(text).filter(
    (piece): piece is BlockPiece => piece.kind === 'block' && piece.group > 0,
  );
}

export function escapeRegex(text: string): string {
  // Only syntax characters: with the `u` flag an escaped `-` or `/` is an error.
  return text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

function digits(arg: string): string {
  const range = /^(\d{1,3})(?:\s*-\s*(\d{1,3}))?$/.exec(arg);
  if (!range) return '\\d+';
  if (range[2] === undefined) return `\\d{${range[1]}}`;
  const [low, high] = [Number(range[1]), Number(range[2])].sort((a, b) => a - b);
  return `\\d{${low},${high}}`;
}

export function choices(arg: string): string[] {
  return arg
    .split('|')
    .map((choice) => choice.trim())
    .filter((choice) => choice.length > 0);
}

function blockSource(piece: BlockPiece, last: boolean): string | { error: string } {
  switch (piece.block) {
    case 'Zahl':
      return digits(piece.arg);
    case 'Wort':
      return '[\\p{L}\\p{N}_-]+';
    case 'Irgendwas':
      // Lazy, so `{Irgendwas}: ` stops at the first colon; greedy at the very
      // end, where lazy would always match nothing.
      return last ? '.*' : '.*?';
    case 'Leerzeichen':
      return '[ \\t]+';
    case 'IP':
      return '\\d{1,3}(?:\\.\\d{1,3}){3}';
    case 'MAC':
      return '(?:[0-9A-Fa-f]{2}[:-]){5}[0-9A-Fa-f]{2}|[0-9A-Fa-f]{4}\\.[0-9A-Fa-f]{4}\\.[0-9A-Fa-f]{4}';
    case 'Datum':
      return '\\d{4}-\\d{1,2}-\\d{1,2}|\\d{1,2}\\.\\d{1,2}\\.(?:\\d{4}|\\d{2})';
    case 'E-Mail':
      return '[\\p{L}\\p{N}._%+-]+@[\\p{L}\\p{N}-]+(?:\\.[\\p{L}\\p{N}-]+)+';
    case 'Eins von': {
      const list = choices(piece.arg);
      if (list.length === 0)
        return { error: t('Bei „Eins von“ fehlen die Möglichkeiten, z. B. {Eins von:INFO|WARN}.') };
      // Longest first, so `WARNING` is not cut down to `WARN`.
      return list
        .sort((a, b) => b.length - a.length)
        .map(escapeRegex)
        .join('|');
    }
    case 'Zeilenanfang':
      return '^';
    case 'Zeilenende':
      return '$';
    case 'Zeilenumbruch':
      return '\\r?\\n';
    case 'Leere Zeile':
      return '^[ \\t]*\\r?\\n';
  }
}

export type Compiled = {
  /** Regular-expression source for CodeMirror and for Rust. */
  source: string;
  /** Number of `{1}`… groups, which is also the number of regex groups. */
  groups: number;
  /** Uses a block that spans lines; find in files cannot do those. */
  multiline: boolean;
};

/**
 * The pattern as a regular expression, or `null` when it has no blocks and is
 * meant literally — then the caller keeps its plain, faster text search.
 */
export function compileSimple(text: string): Compiled | { error: string } | null {
  const pieces = parseSimple(text);
  if (!pieces.some((piece) => piece.kind === 'block')) return null;
  let source = '';
  let multiline = false;
  let groups = 0;
  pieces.forEach((piece, index) => {
    if (piece.kind === 'text') {
      source += escapeRegex(piece.text);
      return;
    }
    const rest = pieces.slice(index + 1);
    const last = rest.every((later) => later.kind === 'block' && later.block === 'Zeilenende');
    const inner = blockSource(piece, last);
    if (typeof inner !== 'string') throw inner;
    const spec = blockSpec(piece.block);
    if (spec.multiline) multiline = true;
    if (spec.captures) {
      groups += 1;
      source += `(${inner})${piece.optional ? '?' : ''}`;
    } else {
      source += piece.optional ? `(?:${inner})?` : inner;
    }
  });
  return { source, groups, multiline };
}

/** {@link compileSimple} without the throw, for callers that show the error. */
export function compileSimpleSafe(text: string): Compiled | { error: string } | null {
  try {
    return compileSimple(text);
  } catch (problem) {
    if (problem && typeof problem === 'object' && 'error' in problem) {
      return problem as { error: string };
    }
    throw problem;
  }
}

/* ── The replacement ───────────────────────────────────── */

export type ReplacePiece =
  | { kind: 'text'; text: string; from: number; to: number }
  /** `{1}`, `{1+10}`, `{2-1}`; group 0 is the whole match. */
  | { kind: 'ref'; group: number; add: number; from: number; to: number }
  /** `{Nr}` counts the replacements, from 1 or from `{Nr:start}`. */
  | { kind: 'counter'; start: number; from: number; to: number };

const REPLACE_RE =
  /\{\s*(?:(\d{1,2})\s*(?:([+-])\s*(\d{1,9}))?|(Nr|Nummer|No)\s*(?::\s*(-?\d{1,9}))?|(Zeilenumbruch|Umbruch|line break|Tab))\s*\}/gi;

/**
 * The replacement split into text and references. A reference to a group the
 * pattern does not have stays text, so `{3}` in a JSON template survives a
 * search that has two blocks.
 */
export function parseReplacement(text: string, groups: number): ReplacePiece[] {
  const pieces: ReplacePiece[] = [];
  let at = 0;
  const pushText = (to: number) => {
    if (to <= at) return;
    const last = pieces[pieces.length - 1];
    if (last?.kind === 'text') {
      last.text += text.slice(at, to);
      last.to = to;
    } else pieces.push({ kind: 'text', text: text.slice(at, to), from: at, to });
  };
  for (const found of text.matchAll(REPLACE_RE)) {
    const from = found.index!;
    const to = from + found[0].length;
    if (found[6]) {
      // Text, but typed as a block: the replace field is one line.
      pushText(from);
      const text = /^tab$/i.test(found[6]) ? '\t' : '\n';
      pieces.push({ kind: 'text', text, from, to });
      at = to;
      continue;
    }
    if (found[4]) {
      pushText(from);
      pieces.push({ kind: 'counter', start: Number(found[5] ?? 1), from, to });
      at = to;
      continue;
    }
    const group = Number(found[1]);
    if (group > groups) continue;
    pushText(from);
    const add = found[2] ? Number(found[3]) * (found[2] === '-' ? -1 : 1) : 0;
    pieces.push({ kind: 'ref', group, add, from, to });
    at = to;
  }
  pushText(text.length);
  return pieces;
}

export function replacementHasRefs(text: string, groups: number): boolean {
  return parseReplacement(text, groups).some((piece) => piece.kind !== 'text');
}

/** `007` + 1 is `008`: a number keeps the width it had. */
function addTo(value: string, add: number): string {
  if (!/^-?\d+$/.test(value)) return value;
  const sum = BigInt(value) + BigInt(add);
  const width = value.replace('-', '').length;
  const body = (sum < 0n ? -sum : sum).toString().padStart(value.startsWith('0') ? width : 0, '0');
  return sum < 0n ? `-${body}` : body;
}

/**
 * `fehler` → `warnung` turns `Fehler` into `Warnung` and `FEHLER` into
 * `WARNUNG`. Anything mixed is left alone, since there is no telling what it
 * meant.
 */
export function matchCase(original: string, replacement: string): string {
  const letters = original.replace(/[^\p{L}]/gu, '');
  if (!letters) return replacement;
  if (letters === letters.toUpperCase() && letters !== letters.toLowerCase()) {
    return replacement.toUpperCase();
  }
  const first = letters[0]!;
  if (first !== first.toLowerCase() && letters.slice(1) === letters.slice(1).toLowerCase()) {
    return replacement.charAt(0).toUpperCase() + replacement.slice(1);
  }
  if (letters === letters.toLowerCase()) return replacement.toLowerCase();
  return replacement;
}

/**
 * What one match turns into.
 *
 * `match` is the regex match (index 0 the whole), or just `[text]` for a plain
 * search; `index` is the 0-based number of this replacement, for `{Nr}`.
 */
export function expandReplacement(
  pieces: readonly ReplacePiece[],
  match: ArrayLike<string | undefined>,
  index: number,
  preserveCase = false,
): string {
  let out = '';
  for (const piece of pieces) {
    if (piece.kind === 'text')
      out += preserveCase ? matchCase(match[0] ?? '', piece.text) : piece.text;
    else if (piece.kind === 'counter') out += String(piece.start + index);
    else {
      const value = match[piece.group] ?? '';
      out += piece.add ? addTo(value, piece.add) : value;
    }
  }
  return out;
}

/**
 * The same replacement in `$1` syntax for find in files, which Rust expands.
 * `null` when it counts or calculates — that only works in open documents.
 */
export function dollarTemplate(pieces: readonly ReplacePiece[]): string | null {
  let out = '';
  for (const piece of pieces) {
    if (piece.kind === 'text') out += piece.text.replace(/\$/g, '$$$$');
    else if (piece.kind === 'ref' && piece.add === 0) out += `\${${piece.group}}`;
    else return null;
  }
  return out;
}

/* ── Explaining a pattern ──────────────────────────────── */

/** „Findet „Gi“, dann eine Zahl (1), dann „/“ …“ — read aloud, as it were. */
export function describeSimple(text: string): string {
  const parts = parseSimple(text).map((piece) => {
    if (piece.kind === 'text') return `„${piece.text}“`;
    const spec = blockSpec(piece.block);
    let phrase = t(spec.phrase);
    if (piece.block === 'Zahl' && piece.arg) {
      phrase = t('eine Zahl mit {digits} Stellen', { digits: piece.arg });
    }
    if (piece.block === 'Eins von') {
      phrase = t('eins von {list}', { list: choices(piece.arg).join(', ') || '…' });
    }
    if (piece.optional) phrase = t('{what} (darf fehlen)', { what: phrase });
    return piece.group ? `${phrase} (${piece.group})` : phrase;
  });
  if (parts.length === 0) return '';
  return t('Findet {parts}.', { parts: parts.join(t(', dann ')) });
}

/* ── From an example ───────────────────────────────────── */

const EXAMPLE_BLOCKS: readonly [BlockId, RegExp][] = [
  ['E-Mail', /[\p{L}\p{N}._%+-]+@[\p{L}\p{N}-]+(?:\.[\p{L}\p{N}-]+)+/u],
  ['MAC', /(?:[0-9A-Fa-f]{2}[:-]){5}[0-9A-Fa-f]{2}|[0-9A-Fa-f]{4}\.[0-9A-Fa-f]{4}\.[0-9A-Fa-f]{4}/],
  ['IP', /\d{1,3}(?:\.\d{1,3}){3}/],
  ['Datum', /\d{4}-\d{1,2}-\d{1,2}|\d{1,2}\.\d{1,2}\.(?:\d{4}|\d{2})/],
  ['Zahl', /\d+/],
];

/**
 * A marked piece of text as a pattern: `ip address 192.0.2.10` becomes
 * `ip address {IP}`. Addresses, dates and numbers turn into blocks, the rest
 * stays as typed, so the pattern finds the marked line and all its siblings.
 */
export function patternFromExample(example: string): string {
  let out = '';
  let rest = example;
  for (;;) {
    let best: { block: BlockId; index: number; length: number } | null = null;
    for (const [block, re] of EXAMPLE_BLOCKS) {
      const found = re.exec(rest);
      if (found && (!best || found.index < best.index)) {
        best = { block, index: found.index, length: found[0].length };
      }
    }
    if (!best) break;
    out += rest.slice(0, best.index) + blockText(best.block);
    rest = rest.slice(best.index + best.length);
  }
  return (out + rest).replace(/\n/g, '{Zeilenumbruch}');
}

/** `{1}`, `{2}` … for every numbered block: the replacement that changes nothing. */
export function identityReplacement(pattern: string): string {
  return parseSimple(pattern)
    .map((piece) => (piece.kind === 'text' ? piece.text : piece.group ? `{${piece.group}}` : ''))
    .join('');
}

/* ── From a regular expression ─────────────────────────── */

const REGEX_TOKENS: readonly [RegExp, (found: RegExpExecArray) => string][] = [
  [/^\\d\{(\d+)(?:,(\d+))?\}/, (f) => blockText('Zahl', false, f[2] ? `${f[1]}-${f[2]}` : f[1]!)],
  [/^(?:\\d\+|\[0-9\]\+)/, () => '{Zahl}'],
  [/^(?:\\w\+|\[a-zA-Z0-9_\]\+|\[A-Za-z0-9_\]\+|\[\\w-\]\+)/, () => '{Wort}'],
  [/^\.[*+]\??/, () => '{Irgendwas}'],
  [/^(?:\\s\+|\[ \\t\]\+| \+)/, () => '{Leerzeichen}'],
  [/^\\r\?\\n|^\\n/, () => '{Zeilenumbruch}'],
  [/^\^/, () => '{Zeilenanfang}'],
  [/^\$/, () => '{Zeilenende}'],
];

/**
 * A regular expression from the internet, as blocks — as far as it goes.
 *
 * Covers the common pieces (`\d+`, `\w+`, `.*`, `\s+`, `^`, `$`, groups around
 * them, escaped characters and alternations of plain words). Returns `null`
 * for anything else instead of guessing: a wrong translation is worse than
 * keeping the regex tab.
 *
 * `groups[i]` is the block number that regex group `i + 1` became, so a `$2`
 * in the replacement can follow it (see {@link regexReplacementToSimple}).
 */
export function regexToSimple(source: string): { pattern: string; groups: number[] } | null {
  let out = '';
  let rest = source;
  let blocks = 0;
  const groups: number[] = [];
  const isNumbered = (block: string) => /^\{(Zahl|Wort|Irgendwas|Leerzeichen|Eins von)/.test(block);
  while (rest.length > 0) {
    if (rest.startsWith('(') && !rest.startsWith('(?')) {
      const close = matchingParen(rest);
      if (close < 0) return null;
      const optional = rest[close + 1] === '?';
      const block = groupBlock(rest.slice(1, close));
      if (!block) return null;
      out += optional ? block.replace(/^\{([^:}]+)/, '{$1?') : block;
      groups.push(++blocks);
      rest = rest.slice(close + (optional ? 2 : 1));
      continue;
    }
    const token = REGEX_TOKENS.map(([re, make]) => {
      const found = re.exec(rest);
      return found ? { text: make(found), length: found[0].length } : null;
    }).find((found) => found !== null);
    if (token) {
      out += token.text;
      if (isNumbered(token.text)) blocks += 1;
      rest = rest.slice(token.length);
      continue;
    }
    const escaped = /^\\([^a-zA-Z0-9])/.exec(rest);
    if (escaped) {
      out += escaped[1];
      rest = rest.slice(2);
      continue;
    }
    if (/^[.*+?()[\]{}|\\]/.test(rest)) return null;
    out += rest[0];
    rest = rest.slice(1);
  }
  return { pattern: out, groups };
}

/** `$1`, `${2}` and `$&` as `{1}`, `{2}` and `{0}`, following {@link regexToSimple}'s numbering. */
export function regexReplacementToSimple(replacement: string, groups: readonly number[]): string {
  return replacement.replace(/\$(\$|&|\{(\d+)\}|\d)/g, (whole, token: string, braced?: string) => {
    if (token === '$') return '$';
    if (token === '&') return '{0}';
    const block = groups[Number(braced ?? token) - 1];
    return block ? `{${block}}` : whole;
  });
}

function matchingParen(text: string): number {
  let depth = 0;
  for (let i = 0; i < text.length; i += 1) {
    if (text[i] === '\\') i += 1;
    else if (text[i] === '(') depth += 1;
    else if (text[i] === ')' && --depth === 0) return i;
  }
  return -1;
}

function groupBlock(inner: string): string | null {
  for (const [re, make] of REGEX_TOKENS) {
    const found = re.exec(inner);
    if (found && found[0].length === inner.length) {
      const block = make(found);
      return /^\{(Zahl|Wort|Irgendwas|Leerzeichen)/.test(block) ? block : null;
    }
  }
  const words = inner.split('|');
  if (words.length > 1 && words.every((word) => /^[\p{L}\p{N} _-]+$/u.test(word))) {
    return blockText('Eins von', false, words.join('|'));
  }
  return null;
}

/* ── Near misses ───────────────────────────────────────── */

export type NearMiss = { line: number; text: string; reason: string };

/**
 * When nothing matches: lines that would, with one thing loosened, and what
 * that thing is. Tried in order of how often it is the culprit.
 */
export function nearMisses(
  pattern: string,
  lines: readonly string[],
  caseSensitive: boolean,
  limit = 3,
): NearMiss[] {
  const tries: [string, string, boolean][] = [
    [t('Groß- und Kleinschreibung ist anders'), pattern, false],
    [
      t('Leerzeichen sind anders (Anzahl oder Tab)'),
      pattern.replace(/[ \t]+/g, '{Leerzeichen}'),
      caseSensitive,
    ],
    [t('Zahlen sind anders'), pattern.replace(/\d+/g, '{Zahl}'), caseSensitive],
  ];
  for (const [reason, loose, sensitive] of tries) {
    if (loose === pattern && sensitive === caseSensitive) continue;
    const compiled = compileSimpleSafe(loose);
    if (compiled && ('error' in compiled || compiled.multiline)) continue;
    let re: RegExp;
    try {
      re = new RegExp(compiled ? compiled.source : escapeRegex(loose), sensitive ? 'u' : 'iu');
    } catch {
      continue;
    }
    const found: NearMiss[] = [];
    for (let i = 0; i < lines.length && found.length < limit; i += 1) {
      if (re.test(lines[i]!)) found.push({ line: i + 1, text: lines[i]!, reason });
    }
    if (found.length > 0) return found;
  }
  return [];
}
