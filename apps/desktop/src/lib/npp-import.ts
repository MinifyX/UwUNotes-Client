/**
 * Einstellungen → „Aus Notepad++ übernehmen…“.
 *
 * Reads a Notepad++ settings folder (`%APPDATA%\Notepad++` by default) and
 * carries over what has a counterpart here:
 *
 * - the active theme (`config.xml` names it, else `stylers.xml`) → a user theme;
 * - macros from `shortcuts.xml`, with their key where it is a free Ctrl chord;
 * - the open tabs from `session.xml`, including the unsaved `new 3` notes,
 *   whose text Notepad++ keeps in its `backup` folder;
 * - user defined languages (`userDefineLang.xml`, `userDefineLangs/*.xml`).
 *
 * Remapped menu keys in `shortcuts.xml` are counted, not taken: the app's own
 * keys are fixed, and the report says so instead of pretending.
 *
 * The parsers are pure (XML text in, data out) so they can be tested without
 * a Notepad++ anywhere near; {@link importFromNotepadPlusPlus} does the I/O.
 */

import { EDITOR_COMMANDS } from '../editor/recording';
import { parseUdl, type UdlSpec } from '../editor/lang/udl';
import { addUserLanguages } from '../editor/languages';
import { joinPath, listDir, nppConfigDir, pickFolder, readTextFile } from './api';
import { openUntitled } from './documents';
import { openPaths } from './files';
import { t } from './i18n';
import { importMacros, type Macro, type MacroStep } from './macros';
import { ask } from './prompt';
import { updateSettings } from './settings';
import { macroShortcutTaken, normalizeMacroShortcut } from './shortcuts';
import { toast } from './toast';
import { importTheme, type ThemeToken, type ThemeValues } from './user-themes';
import { showDocNext } from './workspace';

function parseXml(xml: string): Document | null {
  const doc = new DOMParser().parseFromString(xml, 'application/xml');
  return doc.getElementsByTagName('parsererror').length > 0 ? null : doc;
}

/* ── Theme ─────────────────────────────────────────────── */

/** `FF8000` → `#ff8000`; anything else is not a colour Notepad++ wrote. */
function hex(value: string | null): string | null {
  return value && /^[0-9a-f]{6}$/i.test(value) ? `#${value.toLowerCase()}` : null;
}

/** Global widget styles: [style name, attribute, token]. */
const GLOBAL_MAP: [string, 'fgColor' | 'bgColor', ThemeToken][] = [
  ['Default Style', 'fgColor', '--uwu-ink'],
  ['Default Style', 'bgColor', '--uwu-deep'],
  ['Line number margin', 'bgColor', '--uwu-deep-gutter'],
  ['Line number margin', 'fgColor', '--uwu-code-line-number'],
  ['Current line background colour', 'bgColor', '--uwu-code-active-line'],
  ['Selected text colour', 'bgColor', '--uwu-code-selection'],
  ['Selected text colour', 'bgColor', '--uwu-code-selection-blur'],
  ['Caret colour', 'fgColor', '--uwu-code-cursor'],
  ['Indent guideline style', 'fgColor', '--uwu-code-indent-guide'],
  ['Edge colour', 'fgColor', '--uwu-hairline'],
  ['Smart Highlighting', 'bgColor', '--uwu-code-match'],
  ['Find Mark Style', 'bgColor', '--uwu-code-match-active'],
  ['Bad brace colour', 'fgColor', '--uwu-code-invalid'],
  ['Change History saved', 'fgColor', '--uwu-code-added'],
  ['Change History modified', 'fgColor', '--uwu-code-modified'],
];

/** Syntax colours: the first lexer style that has one wins. */
const SYNTAX_MAP: [ThemeToken, [lexer: string, style: string][]][] = [
  [
    '--uwu-code-keyword',
    [
      ['cpp', 'INSTRUCTION WORD'],
      ['python', 'KEYWORDS'],
    ],
  ],
  [
    '--uwu-code-string',
    [
      ['cpp', 'STRING'],
      ['python', 'STRING'],
    ],
  ],
  [
    '--uwu-code-number',
    [
      ['cpp', 'NUMBER'],
      ['python', 'NUMBER'],
    ],
  ],
  [
    '--uwu-code-comment',
    [
      ['cpp', 'COMMENT LINE'],
      ['cpp', 'COMMENT'],
      ['python', 'COMMENT LINE'],
    ],
  ],
  ['--uwu-code-function', [['python', 'DEF NAME']]],
  [
    '--uwu-code-type',
    [
      ['cpp', 'TYPE WORD'],
      ['python', 'CLASS NAME'],
    ],
  ],
  ['--uwu-code-variable', [['php', 'VARIABLE']]],
  ['--uwu-code-constant', [['cpp', 'PREPROCESSOR']]],
  [
    '--uwu-code-operator',
    [
      ['cpp', 'OPERATOR'],
      ['python', 'OPERATOR'],
    ],
  ],
  [
    '--uwu-code-tag',
    [
      ['html', 'TAG'],
      ['xml', 'TAG'],
    ],
  ],
  [
    '--uwu-code-attribute',
    [
      ['html', 'ATTRIBUTE'],
      ['xml', 'ATTRIBUTE'],
    ],
  ],
];

export type NppTheme = { name: string; dark: boolean; values: ThemeValues };

export function parseStylers(xml: string, name: string): NppTheme | null {
  const doc = parseXml(xml);
  if (!doc) return null;
  const values: ThemeValues = {};

  const widgets = new Map<string, Element>();
  for (const node of Array.from(doc.getElementsByTagName('WidgetStyle'))) {
    const key = node.getAttribute('name');
    if (key && !widgets.has(key)) widgets.set(key, node);
  }
  for (const [style, attribute, token] of GLOBAL_MAP) {
    const colour = hex(widgets.get(style)?.getAttribute(attribute) ?? null);
    if (colour && !values[token]) values[token] = colour;
  }

  const lexers = new Map<string, Element>();
  for (const node of Array.from(doc.getElementsByTagName('LexerType'))) {
    lexers.set(node.getAttribute('name') ?? '', node);
  }
  for (const [token, candidates] of SYNTAX_MAP) {
    for (const [lexer, style] of candidates) {
      const node = Array.from(lexers.get(lexer)?.getElementsByTagName('WordsStyle') ?? []).find(
        (entry) => entry.getAttribute('name') === style,
      );
      const colour = hex(node?.getAttribute('fgColor') ?? null);
      if (colour) {
        values[token] = colour;
        break;
      }
    }
  }

  if (Object.keys(values).length === 0) return null;
  return { name, dark: isDark(values['--uwu-deep'] ?? '#ffffff'), values };
}

function isDark(colour: string): boolean {
  const [r, g, b] = [1, 3, 5].map((at) => parseInt(colour.slice(at, at + 2), 16) / 255);
  return 0.2126 * r! + 0.7152 * g! + 0.0722 * b! < 0.5;
}

/** The theme file `config.xml` points at, or `null` for the default `stylers.xml`. */
export function activeThemePath(configXml: string): string | null {
  const doc = parseXml(configXml);
  if (!doc) return null;
  const node = Array.from(doc.getElementsByTagName('GuiConfig')).find(
    (entry) => entry.getAttribute('name') === 'stylerTheme',
  );
  const path = node?.getAttribute('path')?.trim();
  return path || null;
}

/* ── Macros ────────────────────────────────────────────── */

/** Scintilla messages a recorded Notepad++ macro uses, by CodeMirror command name. */
const SCINTILLA: Record<number, string> = {
  2013: 'selectAll',
  2180: 'deleteCharForward',
  2300: 'cursorLineDown',
  2301: 'selectLineDown',
  2302: 'cursorLineUp',
  2303: 'selectLineUp',
  2304: 'cursorCharLeft',
  2305: 'selectCharLeft',
  2306: 'cursorCharRight',
  2307: 'selectCharRight',
  2308: 'cursorGroupLeft',
  2309: 'selectGroupLeft',
  2310: 'cursorGroupRight',
  2311: 'selectGroupRight',
  2312: 'cursorLineStart',
  2313: 'selectLineStart',
  2314: 'cursorLineEnd',
  2315: 'selectLineEnd',
  2316: 'cursorDocStart',
  2317: 'selectDocStart',
  2318: 'cursorDocEnd',
  2319: 'selectDocEnd',
  2320: 'cursorPageUp',
  2321: 'selectPageUp',
  2322: 'cursorPageDown',
  2323: 'selectPageDown',
  2326: 'deleteCharBackward',
  2328: 'indentLess',
  2329: 'insertNewlineAndIndent',
  2331: 'cursorLineBoundaryBackward',
  2332: 'selectLineBoundaryBackward',
  2335: 'deleteGroupBackward',
  2336: 'deleteGroupForward',
  2338: 'deleteLine',
  2395: 'deleteLineBoundaryBackward',
  2396: 'deleteLineBoundaryForward',
  2404: 'copyLineDown',
  2620: 'moveLineUp',
  2621: 'moveLineDown',
};
const SCI_REPLACESEL = 2170;
const SCI_TAB = 2327;

/** Notepad++'s find dialog, as it appears in a macro (`FindReplaceDlg_rc.h`). */
const FR_INIT = 1700;
const FR_EXEC = 1701;
const FR_BOOLEANS = 1702;
const FR_WHAT = 1601;
const FR_SEARCH_TYPE = 1625;
const FR_EXEC_FIND = 1; // IDOK
const FR_EXEC_NEXT = 1723;
const FR_EXEC_PREV = 1721;
const IDF_WHOLEWORD = 1;
const IDF_MATCHCASE = 2;
const IDF_DOWN = 512;

/** Windows virtual-key code → `KeyboardEvent.code`, for the keys a macro can sit on. */
function keyCode(vk: number): string | null {
  if (vk >= 65 && vk <= 90) return `Key${String.fromCharCode(vk)}`;
  if (vk >= 48 && vk <= 57) return `Digit${vk - 48}`;
  if (vk >= 96 && vk <= 105) return `Numpad${vk - 96}`;
  if (vk >= 112 && vk <= 123) return `F${vk - 111}`;
  return null;
}

function macroShortcut(node: Element): string | null {
  const on = (name: string) => node.getAttribute(name) === 'yes';
  const code = keyCode(Number(node.getAttribute('Key')));
  if (!code || !on('Ctrl') || on('Alt')) return null;
  const shortcut = normalizeMacroShortcut(on('Shift') ? `Ctrl+Shift+${code}` : `Ctrl+${code}`);
  return shortcut && !macroShortcutTaken(shortcut) ? shortcut : null;
}

/** One macro's steps, or `null` when a step has no counterpart here. */
function macroSteps(node: Element): MacroStep[] | null {
  const steps: MacroStep[] = [];
  let find = { query: '', type: 0, flags: IDF_DOWN };
  for (const action of Array.from(node.getElementsByTagName('Action'))) {
    const type = Number(action.getAttribute('type'));
    const message = Number(action.getAttribute('message'));
    const lParam = Number(action.getAttribute('lParam'));
    const sParam = action.getAttribute('sParam') ?? '';

    if (type === 0 || type === 1) {
      if (message === SCI_REPLACESEL) {
        if (sParam) steps.push({ kind: 'input', text: sParam });
        continue;
      }
      if (message === SCI_TAB) {
        steps.push({ kind: 'input', text: '\t' });
        continue;
      }
      const name = SCINTILLA[message];
      if (!name || !EDITOR_COMMANDS[name]) return null;
      steps.push({ kind: 'editor', name });
    } else if (type === 3) {
      if (message === FR_INIT) find = { query: '', type: 0, flags: IDF_DOWN };
      else if (message === FR_WHAT) find.query = sParam;
      else if (message === FR_SEARCH_TYPE) find.type = lParam;
      else if (message === FR_BOOLEANS) find.flags = lParam;
      else if (message === FR_EXEC) {
        const isFind =
          lParam === FR_EXEC_FIND || lParam === FR_EXEC_NEXT || lParam === FR_EXEC_PREV;
        // Extended mode (`\n`, `\t` escapes) and replace/mark/count have no step here.
        if (!isFind || find.type === 1 || !find.query) return null;
        steps.push({
          kind: 'find',
          query: find.query,
          regex: find.type === 2,
          caseSensitive: (find.flags & IDF_MATCHCASE) > 0,
          wholeWord: (find.flags & IDF_WHOLEWORD) > 0,
          back:
            lParam === FR_EXEC_PREV || (lParam === FR_EXEC_FIND && (find.flags & IDF_DOWN) === 0),
        });
      }
      // Other dialog fields (replace text, folders, filters) only matter to
      // the exec kinds refused above.
    } else {
      // Type 2 is a menu command by Notepad++'s own id.
      return null;
    }
  }
  return steps.length > 0 ? steps : null;
}

export type NppShortcuts = {
  macros: Omit<Macro, 'id'>[];
  /** Names of macros with a step that has no counterpart here. */
  skippedMacros: string[];
  /** Remapped menu and editor keys; not taken, see the module comment. */
  remappedKeys: number;
};

export function parseShortcuts(xml: string): NppShortcuts {
  const doc = parseXml(xml);
  const result: NppShortcuts = { macros: [], skippedMacros: [], remappedKeys: 0 };
  if (!doc) return result;
  for (const node of Array.from(doc.getElementsByTagName('Macro'))) {
    const name = (node.getAttribute('name') ?? '').trim();
    const steps = macroSteps(node);
    if (steps) result.macros.push({ name, steps, shortcut: macroShortcut(node) });
    else result.skippedMacros.push(name);
  }
  result.remappedKeys =
    doc.querySelectorAll('InternalCommands > Shortcut').length +
    doc.querySelectorAll('ScintillaKeys > ScintKey').length;
  return result;
}

/* ── Session ───────────────────────────────────────────── */

export type NppSession = {
  /** Files on disk, main view first. */
  files: string[];
  /** Unsaved `new 3` tabs: their text is in the backup file. */
  backups: string[];
};

/** A real path has a separator; `new 3` does not. */
const isPath = (name: string) => /[\\/]/.test(name);

export function parseSession(xml: string): NppSession {
  const doc = parseXml(xml);
  const result: NppSession = { files: [], backups: [] };
  if (!doc) return result;
  for (const view of ['mainView', 'subView']) {
    for (const file of Array.from(doc.querySelectorAll(`Session > ${view} > File`))) {
      const name = file.getAttribute('filename') ?? '';
      const backup = file.getAttribute('backupFilePath') ?? '';
      if (isPath(name)) result.files.push(name);
      else if (backup) result.backups.push(backup);
    }
  }
  return result;
}

/* ── The whole import ──────────────────────────────────── */

async function readText(path: string): Promise<string | null> {
  try {
    return (await readTextFile(path)).text;
  } catch {
    return null;
  }
}

async function languagesIn(dir: string): Promise<UdlSpec[]> {
  const files = [await joinPath(dir, 'userDefineLang.xml')];
  const folder = await joinPath(dir, 'userDefineLangs');
  const entries = await listDir(folder).catch(() => []);
  for (const entry of entries) {
    if (entry.kind === 'file' && entry.name.toLowerCase().endsWith('.xml')) files.push(entry.path);
  }
  const specs = new Map<string, UdlSpec>();
  for (const path of files) {
    const xml = await readText(path);
    for (const spec of xml ? parseUdl(xml) : []) specs.set(spec.id, spec);
  }
  return [...specs.values()];
}

async function themeIn(dir: string): Promise<NppTheme | null> {
  const config = await readText(await joinPath(dir, 'config.xml'));
  const chosen = config ? activeThemePath(config) : null;
  const chosenXml = chosen ? await readText(chosen) : null;
  if (chosen && chosenXml) {
    const base =
      chosen
        .split(/[\\/]/)
        .pop()
        ?.replace(/\.xml$/i, '') ?? '';
    return parseStylers(chosenXml, `Notepad++ ${base}`.trim());
  }
  const stylers = await readText(await joinPath(dir, 'stylers.xml'));
  return stylers ? parseStylers(stylers, 'Notepad++') : null;
}

export async function importFromNotepadPlusPlus(): Promise<void> {
  let dir = await nppConfigDir().catch(() => null);
  if (!dir) {
    toast(
      'info',
      t('Kein Notepad++-Ordner gefunden. Bitte wähle ihn aus (meist %APPDATA%\\Notepad++).'),
    );
    dir = await pickFolder();
  }
  if (!dir) return;

  const theme = await themeIn(dir);
  const shortcutsXml = await readText(await joinPath(dir, 'shortcuts.xml'));
  const shortcuts = shortcutsXml ? parseShortcuts(shortcutsXml) : null;
  const sessionXml = await readText(await joinPath(dir, 'session.xml'));
  const session = sessionXml ? parseSession(sessionXml) : null;
  const languages = await languagesIn(dir);

  const lines: string[] = [];
  if (theme) lines.push(t('Theme „{name}“', { name: theme.name }));
  if (shortcuts?.macros.length) lines.push(t('{count} Makros', { count: shortcuts.macros.length }));
  if (session && session.files.length + session.backups.length > 0) {
    lines.push(
      t('{files} Dateien und {notes} ungespeicherte Tabs', {
        files: session.files.length,
        notes: session.backups.length,
      }),
    );
  }
  if (languages.length) {
    lines.push(
      t('{count} eigene Sprachen ({names})', {
        count: languages.length,
        names: languages.map((spec) => spec.name).join(', '),
      }),
    );
  }
  const skipped: string[] = [];
  if (shortcuts?.skippedMacros.length) {
    skipped.push(
      t('{count} Makros mit Menübefehlen, Ersetzen oder erweitertem Suchmodus ({names})', {
        count: shortcuts.skippedMacros.length,
        names: shortcuts.skippedMacros.join(', '),
      }),
    );
  }
  if (shortcuts?.remappedKeys) {
    skipped.push(
      t('{count} geänderte Tastenkürzel (UwUNotes hat feste Kürzel)', {
        count: shortcuts.remappedKeys,
      }),
    );
  }

  if (lines.length === 0) {
    toast(
      'info',
      t('In {dir} liegen keine Notepad++-Einstellungen, die UwUNotes übernehmen kann.', { dir }),
    );
    return;
  }

  const body = [
    t('Gefunden in {dir}:', { dir }),
    ...lines.map((line) => `• ${line}`),
    ...(skipped.length > 0
      ? ['', t('Nicht übernommen:'), ...skipped.map((line) => `• ${line}`)]
      : []),
  ].join('\n');
  const answer = await ask(t('Aus Notepad++ übernehmen?'), body, [
    { id: 'import', label: t('Übernehmen'), tone: 'primary' },
    { id: 'cancel', label: t('Abbrechen'), tone: 'quiet' },
  ]);
  if (answer !== 'import') return;

  if (theme) {
    const id = importTheme(JSON.stringify(theme));
    if (id) updateSettings({ editorTheme: id });
  }
  if (shortcuts?.macros.length) importMacros(shortcuts.macros);
  addUserLanguages(languages);
  if (session) {
    for (const backup of session.backups) {
      const text = await readText(backup);
      if (text) showDocNext(openUntitled(text));
    }
    await openPaths(session.files);
  }
  toast('success', t('Notepad++-Einstellungen übernommen.'));
}
