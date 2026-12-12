/**
 * The Notepad++ plugins people install first, as built-in plugins: JSON Tools,
 * XML Tools and the encode/decode helpers. Each command works on the
 * selection, or on the whole document when nothing is selected — what the
 * originals do, and what "format this file" means.
 */

import { EditorSelection } from '@codemirror/state';
import type { EditorView } from '@codemirror/view';
import { N_, t } from '../../lib/i18n';
import { getSettings } from '../../lib/settings';
import { toast } from '../../lib/toast';
import { activeView } from '../../lib/views';
import { JsonError, lineAndColumn, parseJson, printJson } from './json-format';
import { registerPlugin } from './registry';
import { formatXml, xmlProblem } from './xml-format';

function indentUnit(): string {
  const { insertSpaces, tabSize } = getSettings();
  return insertSpaces ? ' '.repeat(tabSize) : '\t';
}

/** The main selection, or the whole document when it is empty. */
function target(view: EditorView): { from: number; to: number; whole: boolean } {
  const range = view.state.selection.main;
  return range.empty
    ? { from: 0, to: view.state.doc.length, whole: true }
    : { from: range.from, to: range.to, whole: false };
}

/**
 * Rewrites the target with `convert`. `null` from `convert` means it has
 * already told the user why not; nothing is changed then.
 */
function rewrite(convert: (text: string, view: EditorView, from: number) => string | null): void {
  const view = activeView();
  if (!view) return;
  const { from, to, whole } = target(view);
  const before = view.state.sliceDoc(from, to);
  const insert = convert(before, view, from);
  if (insert === null || insert === before) {
    view.focus();
    return;
  }
  view.dispatch({
    changes: { from, to, insert },
    selection: whole
      ? EditorSelection.cursor(0)
      : EditorSelection.range(from, from + insert.length),
    scrollIntoView: true,
    userEvent: 'input.format',
  });
  view.focus();
}

/** Parses or reports where it broke and puts the cursor there. */
function parseOrReport(text: string, view: EditorView, from: number) {
  try {
    return parseJson(text);
  } catch (error) {
    if (!(error instanceof JsonError)) throw error;
    const { line, column } = lineAndColumn(text, error.offset);
    toast(
      'error',
      t('Kein gültiges JSON: {problem} (Zeile {line}, Spalte {column})', {
        problem: t(error.message),
        line: String(line),
        column: String(column),
      }),
    );
    const at = Math.min(from + error.offset, view.state.doc.length);
    view.dispatch({ selection: EditorSelection.cursor(at), scrollIntoView: true });
    return null;
  }
}

function jsonFormat(sortKeys: boolean, minify = false) {
  rewrite((text, view, from) => {
    const node = parseOrReport(text, view, from);
    return node ? printJson(node, minify ? '' : indentUnit(), sortKeys) : null;
  });
}

function jsonValidate(): void {
  const view = activeView();
  if (!view) return;
  const { from, to } = target(view);
  if (parseOrReport(view.state.sliceDoc(from, to), view, from)) toast('info', t('Gültiges JSON.'));
}

function jsonEscape(): void {
  rewrite((text) => JSON.stringify(text));
}

function jsonUnescape(): void {
  rewrite((text) => {
    const quoted = text.trim().startsWith('"') ? text.trim() : `"${text}"`;
    try {
      const value: unknown = JSON.parse(quoted);
      if (typeof value === 'string') return value;
    } catch {
      // fall through
    }
    toast('error', t('Das ist kein gültiger JSON-String.'));
    return null;
  });
}

function xmlFormat(minify: boolean): void {
  rewrite((text) => {
    const problem = xmlProblem(text);
    if (problem) {
      toast(
        'error',
        t('XML ist nicht wohlgeformt: {problem}', { problem: problem.split('\n')[0] ?? '' }),
      );
      return null;
    }
    return formatXml(text, minify ? '' : indentUnit());
  });
}

function xmlValidate(): void {
  const view = activeView();
  if (!view) return;
  const { from, to } = target(view);
  const problem = xmlProblem(view.state.sliceDoc(from, to));
  if (problem)
    toast(
      'error',
      t('XML ist nicht wohlgeformt: {problem}', { problem: problem.split('\n')[0] ?? '' }),
    );
  else toast('info', t('XML ist wohlgeformt.'));
}

const ENTITIES: Record<string, string> = {
  '&': '&amp;',
  '<': '&lt;',
  '>': '&gt;',
  '"': '&quot;',
  "'": '&#39;',
};

export function encodeEntities(text: string): string {
  return text.replace(/[&<>"']/g, (char) => ENTITIES[char] ?? char);
}

export function decodeEntities(text: string): string {
  // A detached <textarea> decodes every named entity without running anything.
  const area = document.createElement('textarea');
  area.innerHTML = text;
  return area.value;
}

function decodeUrl(text: string): string | null {
  try {
    return decodeURIComponent(text.replace(/\+/g, ' '));
  } catch {
    toast('error', t('Die Auswahl ist nicht gültig URL-kodiert.'));
    return null;
  }
}

export function registerDataTools(): void {
  registerPlugin({
    id: 'json-tools',
    name: N_('JSON-Werkzeuge'),
    description: N_(
      'Formatieren, kompakt machen, Schlüssel sortieren und prüfen — für die Auswahl oder die ganze Datei. Zahlen und Texte bleiben genau so, wie sie geschrieben sind.',
    ),
    defaultEnabled: true,
    commands: [
      { id: 'json-tools.format', title: () => t('JSON formatieren'), run: () => jsonFormat(false) },
      {
        id: 'json-tools.minify',
        title: () => t('JSON kompakt (eine Zeile)'),
        run: () => jsonFormat(false, true),
      },
      {
        id: 'json-tools.sort',
        title: () => t('JSON formatieren, Schlüssel sortiert'),
        run: () => jsonFormat(true),
      },
      { id: 'json-tools.validate', title: () => t('JSON prüfen'), run: jsonValidate },
      { id: 'json-tools.escape', title: () => t('Als JSON-String maskieren'), run: jsonEscape },
      { id: 'json-tools.unescape', title: () => t('JSON-String entmaskieren'), run: jsonUnescape },
    ],
  });

  registerPlugin({
    id: 'xml-tools',
    name: N_('XML-Werkzeuge'),
    description: N_(
      'XML einrücken, kompakt machen und auf Wohlgeformtheit prüfen — für die Auswahl oder die ganze Datei.',
    ),
    defaultEnabled: true,
    commands: [
      { id: 'xml-tools.format', title: () => t('XML formatieren'), run: () => xmlFormat(false) },
      { id: 'xml-tools.minify', title: () => t('XML kompakt'), run: () => xmlFormat(true) },
      { id: 'xml-tools.validate', title: () => t('XML prüfen'), run: xmlValidate },
    ],
  });

  registerPlugin({
    id: 'converters',
    name: N_('Umwandeln'),
    description: N_(
      'URL-Kodierung und HTML-Entities hin und zurück, für die Auswahl oder die ganze Datei.',
    ),
    defaultEnabled: true,
    commands: [
      {
        id: 'converters.url-encode',
        title: () => t('URL-kodieren'),
        run: () => rewrite((text) => encodeURIComponent(text)),
      },
      {
        id: 'converters.url-decode',
        title: () => t('URL-dekodieren'),
        run: () => rewrite(decodeUrl),
      },
      {
        id: 'converters.html-encode',
        title: () => t('HTML-Entities kodieren'),
        run: () => rewrite(encodeEntities),
      },
      {
        id: 'converters.html-decode',
        title: () => t('HTML-Entities dekodieren'),
        run: () => rewrite(decodeEntities),
      },
    ],
  });
}
