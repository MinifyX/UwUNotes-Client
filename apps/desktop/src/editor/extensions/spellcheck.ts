/**
 * Spell checking like Notepad++'s DSpellCheck, entirely on this device.
 *
 * nspell (Hunspell-compatible, in JavaScript) with the German and US English
 * dictionaries runs in `spell.worker.ts`. Neither the worker nor a dictionary
 * is loaded until a tab with the check switched on is on screen, so the app
 * starts exactly as fast with the plugin off — which is its default.
 *
 * The editor side only ever looks at the visible ranges: it picks the words
 * there (`spell-words.ts`), underlines those already known to be wrong, and
 * asks the worker about new ones in one batch shortly after typing stops.
 * Verdicts are cached per language for the session, so scrolling back and
 * forth costs nothing.
 *
 * Per tab, the check can be switched off and the language changed; that lives
 * in a `StateField`, so it travels with the document's state. The language a
 * new tab starts with is the one picked last.
 *
 * The one piece of UI is the suggestions menu on a right-click (or the
 * "Vorschläge" command): the editor asks {@link SpellMenuHost} to draw the
 * app's `ContextMenu`, the way `lib/prompt.ts` asks `PromptHost`.
 */

import { StateEffect, StateField, type Extension } from '@codemirror/state';
import {
  Decoration,
  EditorView,
  ViewPlugin,
  type DecorationSet,
  type ViewUpdate,
} from '@codemirror/view';
import { language as uiLanguage, N_, t } from '../../lib/i18n';
import { toast } from '../../lib/toast';
import { activeView, allViews } from '../../lib/views';
import { registerPlugin } from './registry';
import type { SpellQuestion, SpellRequest, SpellResponse } from './spell.worker';
import { checkableWords, type SpellLang } from './spell-words';

/* ── Words the user vouched for ────────────────────────── */

const WORDS_KEY = 'uwunotes.spellcheck.words';
const LANG_KEY = 'uwunotes.spellcheck.lang';

function loadWords(): Set<string> {
  try {
    const parsed: unknown = JSON.parse(window.localStorage.getItem(WORDS_KEY) ?? '[]');
    return new Set(Array.isArray(parsed) ? parsed.filter((w) => typeof w === 'string') : []);
  } catch {
    return new Set();
  }
}

/** "Zum Wörterbuch hinzufügen": kept, for every language. */
const userWords = loadWords();
/** "Ignorieren": until the app closes, as in DSpellCheck. */
const ignored = new Set<string>();

function defaultLang(): SpellLang {
  const stored = window.localStorage.getItem(LANG_KEY);
  if (stored === 'de' || stored === 'en') return stored;
  return uiLanguage() === 'de' ? 'de' : 'en';
}

/* ── Per-tab state ─────────────────────────────────────── */

type TabSpell = { on: boolean; lang: SpellLang };

const setTabSpell = StateEffect.define<TabSpell>();
/** Fired after the worker answered, so every view redraws its marks. */
const refresh = StateEffect.define<null>();

const tabSpell = StateField.define<TabSpell>({
  create: () => ({ on: true, lang: defaultLang() }),
  update(value, tr) {
    for (const effect of tr.effects) if (effect.is(setTabSpell)) value = effect.value;
    return value;
  },
});

/* ── The worker ────────────────────────────────────────── */

let worker: Worker | undefined;
let nextId = 0;
const pending = new Map<number, (response: SpellResponse) => void>();
let failureShown = false;

function ask(request: SpellQuestion): Promise<string[]> {
  if (!worker) {
    worker = new Worker(new URL('./spell.worker.ts', import.meta.url), { type: 'module' });
    worker.onmessage = (event: MessageEvent<SpellResponse>) => {
      pending.get(event.data.id)?.(event.data);
      pending.delete(event.data.id);
    };
    // A worker that cannot start fails every open question; the next one starts a new worker.
    worker.onerror = () => {
      for (const [id, answer] of pending) answer({ id, error: 'worker failed' });
      pending.clear();
      worker?.terminate();
      worker = undefined;
    };
  }
  const id = nextId++;
  worker.postMessage({ ...request, id } satisfies SpellRequest);
  return new Promise((resolve, reject) => {
    pending.set(id, (response) => {
      if (response.error === undefined) return resolve(response.words ?? []);
      if (!failureShown) toast('error', t('Das Wörterbuch konnte nicht geladen werden.'));
      failureShown = true;
      reject(new Error(response.error));
    });
  });
}

/** `true` = misspelt. Missing = not asked yet. */
const verdicts: Record<SpellLang, Map<string, boolean>> = { de: new Map(), en: new Map() };
/** Asked and not yet answered, so nobody asks twice. */
const asking: Record<SpellLang, Set<string>> = { de: new Set(), en: new Set() };
/** Waiting for the next batch. */
const queued: Record<SpellLang, Set<string>> = { de: new Set(), en: new Set() };
let batchTimer: ReturnType<typeof setTimeout> | undefined;

function misspelt(lang: SpellLang, word: string): boolean | undefined {
  if (userWords.has(word) || ignored.has(word)) return false;
  return verdicts[lang].get(word);
}

function redrawAll(): void {
  for (const view of allViews()) view.dispatch({ effects: refresh.of(null) });
}

/** Batches the words seen since the last call into one request per language. */
function scheduleAsk(): void {
  clearTimeout(batchTimer);
  batchTimer = setTimeout(() => {
    for (const lang of ['de', 'en'] as const) {
      const words = [...queued[lang]];
      queued[lang].clear();
      if (!words.length) continue;
      void ask({ lang, check: words }).then(
        (wrong) => {
          const set = new Set(wrong);
          for (const word of words) verdicts[lang].set(word, set.has(word));
          for (const word of words) asking[lang].delete(word);
          redrawAll();
        },
        // Unasked again, so the next edit retries.
        () => words.forEach((word) => asking[lang].delete(word)),
      );
    }
  }, 200);
}

/* ── Underlines ────────────────────────────────────────── */

const misspeltMark = Decoration.mark({
  class: 'cm-uwuSpell',
  attributes: { 'aria-invalid': 'spelling' },
});

function buildMarks(view: EditorView): DecorationSet {
  const { on, lang } = view.state.field(tabSpell);
  if (!on) return Decoration.none;
  // The word being typed at the caret is left alone until it is finished.
  const caret = view.state.selection.main;
  const marks = [];
  let unknown = false;
  for (const { from, to } of view.visibleRanges) {
    for (const word of checkableWords(view.state, from, to)) {
      if (caret.empty && word.to === caret.head) continue;
      const verdict = misspelt(lang, word.word);
      if (verdict) marks.push(misspeltMark.range(word.from, word.to));
      else if (verdict === undefined && !asking[lang].has(word.word)) {
        asking[lang].add(word.word);
        queued[lang].add(word.word);
        unknown = true;
      }
    }
  }
  if (unknown) scheduleAsk();
  return Decoration.set(marks, true);
}

const spellPlugin = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;

    constructor(view: EditorView) {
      this.decorations = buildMarks(view);
    }

    update(update: ViewUpdate) {
      if (
        update.docChanged ||
        update.viewportChanged ||
        update.selectionSet ||
        update.startState.field(tabSpell) !== update.state.field(tabSpell) ||
        update.transactions.some((tr) => tr.effects.some((e) => e.is(refresh)))
      )
        this.decorations = buildMarks(update.view);
    }
  },
  {
    decorations: (plugin) => plugin.decorations,
    eventHandlers: {
      contextmenu(event, view) {
        const pos = view.posAtCoords({ x: event.clientX, y: event.clientY });
        if (pos === null || !openMenuAt(view, pos, event.clientX, event.clientY)) return false;
        event.preventDefault();
        return true;
      },
    },
  },
);

/** The underlined word around `pos`, if there is one. */
function misspeltAt(view: EditorView, pos: number): { from: number; to: number } | null {
  let found: { from: number; to: number } | null = null;
  view.plugin(spellPlugin)?.decorations.between(pos, pos, (from, to) => {
    found = { from, to };
    return false;
  });
  return found;
}

/* ── The suggestions menu ──────────────────────────────── */

export type SpellMenu = {
  x: number;
  y: number;
  word: string;
  /** `null` while the worker is still looking. */
  suggestions: string[] | null;
  replace: (suggestion: string) => void;
  close: () => void;
};

let menu: SpellMenu | null = null;
const menuListeners = new Set<() => void>();

function setMenu(next: SpellMenu | null): void {
  menu = next;
  for (const listener of menuListeners) listener();
}

export function subscribeSpellMenu(listener: () => void): () => void {
  menuListeners.add(listener);
  return () => menuListeners.delete(listener);
}

export function spellMenu(): SpellMenu | null {
  return menu;
}

export function addToDictionary(word: string): void {
  userWords.add(word);
  try {
    window.localStorage.setItem(WORDS_KEY, JSON.stringify([...userWords]));
  } catch {
    // Private storage can refuse; the word still counts for this run.
  }
  redrawAll();
}

export function ignoreWord(word: string): void {
  ignored.add(word);
  redrawAll();
}

function openMenuAt(view: EditorView, pos: number, x: number, y: number): boolean {
  const range = misspeltAt(view, pos);
  if (!range) return false;
  const { from, to } = range;
  const word = view.state.sliceDoc(from, to);
  const doc = view.state.doc;
  const opened: SpellMenu = {
    x,
    y,
    word,
    suggestions: null,
    replace: (suggestion) => {
      // Only if the text has not moved under the menu in the meantime.
      if (view.state.doc === doc)
        view.dispatch({ changes: { from, to, insert: suggestion }, userEvent: 'input.spellcheck' });
    },
    close: () => {
      if (menu?.close === opened.close) setMenu(null);
      view.focus();
    },
  };
  setMenu(opened);
  ask({ lang: view.state.field(tabSpell).lang, suggest: word }).then(
    (suggestions) => {
      if (menu === opened) setMenu({ ...opened, suggestions });
    },
    () => {
      if (menu === opened) setMenu({ ...opened, suggestions: [] });
    },
  );
  return true;
}

/* ── Commands ──────────────────────────────────────────── */

/** The view, if this tab has the plugin's state; it has whenever the plugin is on. */
function spellView(): EditorView | undefined {
  const view = activeView();
  return view?.state.field(tabSpell, false) ? view : undefined;
}

function toggleTab(): void {
  const view = spellView();
  if (!view) return;
  const current = view.state.field(tabSpell);
  view.dispatch({ effects: setTabSpell.of({ ...current, on: !current.on }) });
  toast(
    'info',
    current.on
      ? t('Rechtschreibprüfung in diesem Tab aus.')
      : t('Rechtschreibprüfung in diesem Tab an.'),
  );
  view.focus();
}

function setLang(lang: SpellLang): void {
  const view = spellView();
  if (!view) return;
  try {
    window.localStorage.setItem(LANG_KEY, lang);
  } catch {
    // Only the default for new tabs is lost.
  }
  view.dispatch({ effects: setTabSpell.of({ on: true, lang }) });
  view.focus();
}

function suggestAtCaret(): void {
  const view = spellView();
  if (!view) return;
  const pos = view.state.selection.main.head;
  // No coordinates while the caret is scrolled away; the menu then opens at the editor.
  const coords = view.coordsAtPos(pos) ?? view.contentDOM.getBoundingClientRect();
  if (!openMenuAt(view, pos, coords.left, coords.bottom)) {
    toast('info', t('Am Cursor steht kein falsch geschriebenes Wort.'));
    view.focus();
  }
}

function spellcheck(): Extension {
  return [
    tabSpell,
    spellPlugin,
    EditorView.baseTheme({
      '.cm-uwuSpell': {
        textDecoration: 'underline wavy var(--uwu-code-invalid)',
        textDecorationSkipInk: 'none',
        textUnderlineOffset: '3px',
      },
    }),
  ];
}

const extension = spellcheck();

export function registerSpellcheck(): void {
  registerPlugin({
    id: 'spellcheck',
    name: N_('Rechtschreibprüfung'),
    description: N_(
      'Unterstreicht falsch geschriebene Wörter auf Deutsch oder Englisch, mit Vorschlägen per Rechtsklick. Prüft nur auf diesem Gerät; in Code nur Kommentare und Texte.',
    ),
    defaultEnabled: false,
    build: () => extension,
    commands: [
      {
        id: 'spellcheck.suggest',
        title: () => t('Rechtschreibvorschläge für das Wort am Cursor'),
        run: suggestAtCaret,
      },
      {
        id: 'spellcheck.toggle-tab',
        title: () => t('Rechtschreibprüfung in diesem Tab ein/aus'),
        run: toggleTab,
      },
      {
        id: 'spellcheck.lang-de',
        title: () => t('Rechtschreibung: Deutsch'),
        run: () => setLang('de'),
      },
      {
        id: 'spellcheck.lang-en',
        title: () => t('Rechtschreibung: Englisch (USA)'),
        run: () => setLang('en'),
      },
    ],
  });
}
