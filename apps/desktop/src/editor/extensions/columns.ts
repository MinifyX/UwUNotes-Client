/**
 * Column tools in the spirit of Notepad++'s Columns++: line up delimited text,
 * sort lines by what a block selection covers, number a block and add it up.
 *
 * "The column" is whatever the block selection (Alt+drag) covers, not a field
 * number in a dialog: after "Spalten ausrichten" a column is something you can
 * see and drag over. The one question the plugin asks — which delimiter — goes
 * through `lib/prompt.ts`, the app's own dialog, so there is no UI here.
 */

import { EditorSelection, type EditorState } from '@codemirror/state';
import type { EditorView } from '@codemirror/view';
import { locale, N_, t } from '../../lib/i18n';
import { ask, askText } from '../../lib/prompt';
import { toast } from '../../lib/toast';
import { activeView } from '../../lib/views';
import { registerPlugin } from './registry';

/* ── Pure logic (tested in columns.test.ts) ────────────── */

export type Delimiter = '\t' | ',' | ';' | '|' | ' ';

/** Spaces are padding, never data: `' '` means "two or more spaces, or a tab". */
export function splitCells(line: string, delimiter: Delimiter): string[] {
  if (delimiter === ' ') {
    const indent = /^\s*/.exec(line)?.[0] ?? '';
    const rest = line.slice(indent.length).trimEnd();
    if (!rest) return [line];
    const cells = rest.split(/ {2,}|\t+/);
    cells[0] = indent + cells[0];
    return cells;
  }
  // Quote-aware, so "Berlin, Mitte" stays one CSV cell. A quote opens only at
  // the start of a cell (or as the second half of ""), so an inch mark or a
  // stray quote in a log line does not swallow the rest of it.
  const cells: string[] = [];
  let cell = '';
  let quoted = false;
  for (const char of line) {
    if (char === '"' && (quoted || cell.trim() === '' || cell.endsWith('"'))) quoted = !quoted;
    if (char === delimiter && !quoted) {
      cells.push(cell);
      cell = '';
    } else cell += char;
  }
  cells.push(cell);
  return cells;
}

function joinCells(cells: string[], delimiter: Delimiter): string {
  return cells.join(delimiter === ' ' ? '  ' : delimiter);
}

/**
 * Pads every cell but the last to its column's width, so the delimiters line
 * up. Lines without the delimiter (blank lines, a title) stay as they are and
 * do not widen anything.
 */
export function alignColumns(lines: string[], delimiter: Delimiter): string[] {
  const rows = lines.map((line) => {
    const cells = splitCells(line, delimiter);
    return cells.length > 1 ? cells.map((cell) => cell.trimEnd()) : null;
  });
  const widths: number[] = [];
  for (const row of rows) {
    // shortcut: counts UTF-16 units, so CJK and emoji columns drift; use a wcwidth table if that matters.
    // The last cell is never padded, so it does not widen its column either.
    row?.slice(0, -1).forEach((cell, index) => {
      widths[index] = Math.max(widths[index] ?? 0, cell.length);
    });
  }
  return rows.map((row, index) => {
    if (!row) return lines[index] ?? '';
    const last = row.length - 1;
    const padded = row.map((cell, column) =>
      column === last ? cell : cell.padEnd(widths[column] ?? 0),
    );
    return joinCells(padded, delimiter);
  });
}

/** The inverse: takes the padding back out (and any trailing spaces in a cell with it). */
export function unalignColumns(lines: string[], delimiter: Delimiter): string[] {
  return lines.map((line) => {
    const cells = splitCells(line, delimiter);
    return cells.length > 1
      ? joinCells(
          cells.map((cell) => cell.trimEnd()),
          delimiter,
        )
      : line;
  });
}

/** The delimiter on the most lines, so Enter in the question is usually right. */
export function guessDelimiter(lines: string[]): Delimiter {
  let best: Delimiter = ' ';
  let bestCount = 0;
  for (const candidate of ['\t', ';', '|', ','] as const) {
    const count = lines.filter((line) => line.includes(candidate)).length;
    if (count > bestCount) [best, bestCount] = [candidate, count];
  }
  return best;
}

const NUMBER = /(^|[^\w.,'])([+-]?\d[\d.,']*\d|[+-]?\d)/g;

/**
 * "1.234,5", "1,234.5", "1'234.5", "3,5" and "3.5" all read as numbers; with
 * one separator kind used once it is the decimal mark. Groups after a
 * thousands separator must have three digits, so IPs and dates are not numbers.
 */
export function parseNumber(token: string): number | null {
  const text = token.replace(/'/g, '');
  const lastDot = text.lastIndexOf('.');
  const lastComma = text.lastIndexOf(',');
  let decimal = '';
  if (lastDot >= 0 && lastComma >= 0) decimal = lastDot > lastComma ? '.' : ',';
  else if (lastDot >= 0 && text.indexOf('.') === lastDot) decimal = '.';
  else if (lastComma >= 0 && text.indexOf(',') === lastComma) decimal = ',';

  const cut = decimal ? text.lastIndexOf(decimal) : text.length;
  const whole = text.slice(0, cut);
  const fraction = decimal ? text.slice(cut + 1) : undefined;
  const groups = whole.split(/[.,]/);
  if (groups.slice(1).some((group) => group.length !== 3)) return null;
  if (fraction !== undefined && !/^\d+$/.test(fraction)) return null;
  const value = Number(groups.join('') + (fraction === undefined ? '' : `.${fraction}`));
  return Number.isFinite(value) ? value : null;
}

/** Every number in the text, in order. */
export function numbersIn(text: string): number[] {
  const found: number[] = [];
  for (const match of text.matchAll(NUMBER)) {
    const value = parseNumber(match[2] ?? '');
    if (value !== null) found.push(value);
  }
  return found;
}

/**
 * Stable sort of `lines` by `keys`. Numeric keys use their first number; a key
 * without one goes to the end in both directions, where it is easy to find.
 */
export function sortByKeys(
  lines: string[],
  keys: string[],
  numeric: boolean,
  descending: boolean,
): string[] {
  const collator = new Intl.Collator(locale(), { numeric: true, sensitivity: 'variant' });
  const rows = lines.map((line, index) => {
    const key = keys[index] ?? '';
    return { line, key, value: numeric ? (numbersIn(key)[0] ?? null) : null };
  });
  const sign = descending ? -1 : 1;
  rows.sort((left, right) => {
    if (!numeric) return sign * collator.compare(left.key.trim(), right.key.trim());
    if (left.value === null || right.value === null) {
      return (left.value === null ? 1 : 0) - (right.value === null ? 1 : 0);
    }
    return sign * (left.value - right.value);
  });
  return rows.map((row) => row.line);
}

/**
 * "1" or "001 5" or "10, -2": a start and an optional step. Leading zeros on
 * the start set the width, the way a numbered list in a file is written.
 */
export function parseSequence(
  input: string,
): { start: number; step: number; width: number } | null {
  const match = /^\s*([+-]?\d+)(?:\s*[\s,;]\s*([+-]?\d+))?\s*$/.exec(input);
  if (!match) return null;
  const startText = match[1] ?? '0';
  const digits = startText.replace(/^[+-]/, '');
  const start = Number(startText);
  const step = match[2] === undefined ? 1 : Number(match[2]);
  // Past 2^53 the sums go wrong and String() switches to "1e+21".
  if (!Number.isSafeInteger(start) || !Number.isSafeInteger(step) || digits.length > 15)
    return null;
  return { start, step, width: digits.startsWith('0') ? digits.length : 0 };
}

export function sequence(start: number, step: number, width: number, count: number): string[] {
  return Array.from({ length: count }, (_, index) => {
    const value = start + index * step;
    const digits = String(Math.abs(value)).padStart(width, '0');
    return value < 0 ? `-${digits}` : digits;
  });
}

/* ── Commands ──────────────────────────────────────────── */

/** The whole lines the selection touches, or every line when nothing is selected. */
export function lineBlock(state: EditorState): { from: number; to: number; lines: string[] } {
  const { ranges } = state.selection;
  const empty = ranges.every((range) => range.empty);
  // Ranges are sorted, so the first starts lowest and the last ends highest.
  const lastRange = ranges[ranges.length - 1];
  const from = empty ? 0 : (ranges[0]?.from ?? 0);
  let to = empty || !lastRange ? state.doc.length : lastRange.to;
  // A selection dragged down to the start of a line does not contain that line.
  if (lastRange && !lastRange.empty && to > from && state.doc.lineAt(to).from === to) to -= 1;
  const first = state.doc.lineAt(from);
  const last = state.doc.lineAt(to);
  const lines: string[] = [];
  for (let number = first.number; number <= last.number; number += 1) {
    lines.push(state.doc.line(number).text);
  }
  return { from: first.from, to: last.to, lines };
}

/**
 * Line by line rather than one big replacement: unchanged lines stay untouched,
 * so bookmarks, the git gutter and the undo entry only see what really moved.
 */
function replaceBlock(
  view: EditorView,
  block: { from: number; to: number; lines: string[] },
  lines: string[],
) {
  const { doc } = view.state;
  const firstNumber = doc.lineAt(block.from).number;
  const changes = lines.flatMap((text, index) => {
    if (text === block.lines[index]) return [];
    const line = doc.line(firstNumber + index);
    return [{ from: line.from, to: line.to, insert: text }];
  });
  if (changes.length > 0) {
    const insert = lines.join(view.state.lineBreak);
    view.dispatch({
      changes,
      selection: EditorSelection.range(block.from, block.from + insert.length),
      scrollIntoView: true,
      userEvent: 'input.format',
    });
  }
  view.focus();
}

async function askDelimiter(lines: string[], title: string): Promise<Delimiter | null> {
  const options: { id: Delimiter; label: string }[] = [
    { id: '\t', label: t('Tab') },
    { id: ';', label: t('Semikolon') },
    { id: ',', label: t('Komma') },
    { id: '|', label: t('Pipe |') },
    { id: ' ', label: t('Mehrere Leerzeichen') },
  ];
  const guess = guessDelimiter(lines);
  // The guess goes first: the first button is the one Enter lands on.
  options.sort((left, right) => Number(right.id === guess) - Number(left.id === guess));
  const answer = await ask(title, t('Woran sind die Spalten getrennt?'), [
    ...options.map(({ id, label }) => ({
      id,
      label,
      tone: id === guess ? ('primary' as const) : ('quiet' as const),
    })),
    { id: 'cancel', label: t('Abbrechen'), tone: 'quiet' },
  ]);
  return options.find((option) => option.id === answer)?.id ?? null;
}

async function realign(align: boolean): Promise<void> {
  const before = activeView();
  if (!before) return;
  const delimiter = await askDelimiter(
    lineBlock(before.state).lines,
    align ? t('Spalten ausrichten') : t('Ausrichtung entfernen'),
  );
  // Read the block again: the dialog was open, and the view is the one to edit now.
  const view = activeView();
  if (!view || delimiter === null) return view?.focus();
  const block = lineBlock(view.state);
  replaceBlock(view, block, (align ? alignColumns : unalignColumns)(block.lines, delimiter));
}

/**
 * The key of each line is what the block selection covers on it; a cursor
 * without a width means "from here to the end of the line".
 */
function sortByBlock(numeric: boolean, descending: boolean): void {
  const view = activeView();
  if (!view) return;
  const { state } = view;
  const { ranges } = state.selection;
  if (ranges.length < 2) {
    toast('info', t('Bitte zuerst eine Blockauswahl über die Spalte ziehen (Alt + Ziehen).'));
    return;
  }
  const keys = new Map<number, string>();
  for (const range of ranges) {
    const line = state.doc.lineAt(range.from);
    if (!keys.has(line.number)) {
      keys.set(line.number, state.sliceDoc(range.from, range.empty ? line.to : range.to));
    }
  }
  const block = lineBlock(state);
  const firstNumber = state.doc.lineAt(block.from).number;
  const lineKeys = block.lines.map((_, index) => keys.get(firstNumber + index) ?? '');
  replaceBlock(view, block, sortByKeys(block.lines, lineKeys, numeric, descending));
}

async function insertSequence(): Promise<void> {
  if (!activeView()) return;
  const input = await askText(
    t('Zahlenreihe einfügen'),
    t(
      'Start und optional Schritt, zum Beispiel „1“, „10 5“ oder „001 1“. Führende Nullen am Start bestimmen die Breite. Eingefügt wird an jedem Cursor der Block- oder Mehrfachauswahl, von oben nach unten.',
    ),
    { value: '1 1', label: t('Start und Schritt'), confirm: t('Zahlen einfügen') },
  );
  const view = activeView();
  if (!view || input === null) return view?.focus();
  const parsed = parseSequence(input);
  if (!parsed) {
    toast('error', t('Bitte eine ganze Zahl als Start und optional eine als Schritt eingeben.'));
    view.focus();
    return;
  }
  const ranges = view.state.selection.ranges;
  const numbers = sequence(parsed.start, parsed.step, parsed.width, ranges.length);
  // changeByRange visits the ranges in document order, so this counts top to bottom.
  let index = 0;
  view.dispatch(
    view.state.changeByRange((range) => {
      const insert = numbers[index++] ?? '';
      return {
        changes: { from: range.from, to: range.to, insert },
        range: EditorSelection.range(range.from, range.from + insert.length),
      };
    }),
    { scrollIntoView: true, userEvent: 'input' },
  );
  view.focus();
}

function sumSelection(): void {
  const view = activeView();
  if (!view) return;
  const values = view.state.selection.ranges.flatMap((range) =>
    numbersIn(view.state.sliceDoc(range.from, range.to)),
  );
  if (values.length === 0) {
    toast('info', t('In der Auswahl stehen keine Zahlen.'));
    return;
  }
  const sum = values.reduce((total, value) => total + value, 0);
  // Ten digits hide float noise (0.1 + 0.2) without rounding real decimals away.
  const format = new Intl.NumberFormat(locale(), { maximumFractionDigits: 10 });
  toast(
    'info',
    t('Summe {sum} · Durchschnitt {average} · {count} Zahlen', {
      sum: format.format(sum),
      average: format.format(sum / values.length),
      count: String(values.length),
    }),
  );
}

export function registerColumnTools(): void {
  registerPlugin({
    id: 'column-tools',
    name: N_('Spalten-Werkzeuge'),
    description: N_(
      'Richtet Spalten an Tab, Komma, Semikolon, Pipe oder Leerzeichen aus, sortiert Zeilen nach der Blockauswahl, fügt Zahlenreihen ein und summiert markierte Zahlen.',
    ),
    defaultEnabled: true,
    commands: [
      { id: 'column-tools.align', title: () => t('Spalten ausrichten…'), run: () => realign(true) },
      {
        id: 'column-tools.unalign',
        title: () => t('Ausrichtung entfernen…'),
        run: () => realign(false),
      },
      {
        id: 'column-tools.sort-text-ascending',
        title: () => t('Nach Blockauswahl sortieren (A–Z)'),
        run: () => sortByBlock(false, false),
      },
      {
        id: 'column-tools.sort-text-descending',
        title: () => t('Nach Blockauswahl sortieren (Z–A)'),
        run: () => sortByBlock(false, true),
      },
      {
        id: 'column-tools.sort-number-ascending',
        title: () => t('Nach Blockauswahl sortieren (Zahlen aufsteigend)'),
        run: () => sortByBlock(true, false),
      },
      {
        id: 'column-tools.sort-number-descending',
        title: () => t('Nach Blockauswahl sortieren (Zahlen absteigend)'),
        run: () => sortByBlock(true, true),
      },
      { id: 'column-tools.sequence', title: () => t('Zahlenreihe einfügen…'), run: insertSequence },
      {
        id: 'column-tools.sum',
        title: () => t('Zahlen in der Auswahl summieren'),
        run: sumSelection,
      },
    ],
  });
}
