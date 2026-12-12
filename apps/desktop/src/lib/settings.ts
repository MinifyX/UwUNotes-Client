/**
 * The settings, kept in the page's own storage.
 *
 * Only preferences live here — how things look and behave. Nothing about a
 * file: open documents, the layout and the drafts are the session's business
 * (`lib/session.ts`) and live on the Rust side.
 *
 * Read with {@link useSettings} in a component, {@link getSettings} outside
 * React. Everything that comes back from storage goes through
 * {@link sanitize} first: the file is JSON on the user's disk, and a hand-edit
 * that turned `fontSize` into `"big"` must not brick the editor.
 */

import {
  applyAppearance as applyToRoot,
  applyUiFont,
  isFontChoice,
  QUERIES,
  resolveAppearance,
  type ContrastSetting,
  type FontChoice,
} from '@uwusuite/design';
import { useSyncExternalStore } from 'react';
import pkg from '../../package.json';
import { language } from './i18n';

export type ThemeSetting = 'system' | 'light' | 'dark';
export type { ContrastSetting };
/** German or English; "system" follows what the system prefers. */
export type LanguageSetting = 'system' | 'de' | 'en';
/** Animations: follow the system's reduced-motion setting, or override it. */
export type MotionSetting = 'system' | 'on' | 'off';
/** How much of Nyu there is. `neutral` keeps the cat but drops the chatter. */
export type ToneSetting = 'playful' | 'neutral';
export type WrapSetting = 'off' | 'window';
/** What the caret looks like — the terminal habit, carried into the editor. */
export type CaretStyle = 'line' | 'block' | 'underline';

export type Settings = {
  language: LanguageSetting;
  theme: ThemeSetting;
  /** The id of a theme from `editor/themes.ts`; the UwU one by default. */
  editorTheme: string;
  /** High contrast: black on white or white on black, the suite's own. */
  contrast: ContrastSetting;
  motion: MotionSetting;
  tone: ToneSetting;
  /** The interface's font (menus, dialogs, sidebar); the editor has `fontFamily`. */
  uiFont: FontChoice;

  /** The editor's font: a bundled one or any family the system has. */
  fontFamily: string;
  fontSize: number;
  lineHeight: number;
  /** Ligatures are off by default: Fira Code is lovely and not everyone agrees. */
  ligatures: boolean;

  tabSize: number;
  /** Tab inserts spaces. Off writes a real tab, which is what a Makefile needs. */
  insertSpaces: boolean;
  wrap: WrapSetting;
  caretStyle: CaretStyle;
  caretBlink: boolean;

  lineNumbers: boolean;
  minimap: boolean;
  indentGuides: boolean;
  highlightActiveLine: boolean;
  /** Dots for spaces, arrows for tabs. */
  showWhitespace: boolean;
  /** A thin line at `printMarginColumn`. */
  printMargin: boolean;
  printMarginColumn: number;
  bracketMatching: boolean;
  closeBrackets: boolean;
  autocomplete: boolean;
  /** Every other occurrence of the word under the caret gets a soft box. */
  highlightSelectionMatches: boolean;

  trimTrailingWhitespaceOnSave: boolean;
  ensureFinalNewlineOnSave: boolean;
  /** Seconds between automatic saves of a file that has a path; 0 is off. */
  autosaveSeconds: number;
  /** From this many megabytes on a file opens read-only in the large-file view. */
  largeFileMb: number;

  /** Zeitreise: automatic versions of every file and note. See `lib/history.ts`. */
  history: boolean;
  /** How many days daily versions are kept for. */
  historyRetentionDays: number;

  /** What a new, never-saved file is written as. */
  defaultEncoding: string;
  defaultEol: 'lf' | 'crlf';

  restoreSession: boolean;
  /** Look for a newer version shortly after starting. See `lib/updates.ts`. */
  autoCheckUpdates: boolean;
  /** A coloured bar on the tab and in the gutter, from `git status`. */
  gitIndicators: boolean;
  /** The per-line marks beside the text, from `git diff`. Costs one git call per file. */
  gitGutter: boolean;
  /** Little sounds on save and on error. Off by default — see docs/design.md. */
  sounds: boolean;
  soundVolume: number;

  /**
   * How much Nyu does at all. `quiet` keeps her to calm moments (an empty tab,
   * a save, a long search) and silences tips, gimmicks and level toasts; `off`
   * hides her everywhere. The switches below fine-tune `normal`. See {@link nyuOn}.
   */
  nyuMode: NyuMode;
  /** The little Nyu at the left end of the status bar. */
  nyuCompanion: boolean;
  /** Easter eggs, petting reactions and cameos: the parts of Nyu that are pure play. */
  nyuGimmicks: boolean;
  /** Seasonal hats and the cameos that go with an occasion. */
  nyuOccasions: boolean;
  /** XP, levels and achievements. Off stops counting and hides them. */
  nyuLevels: boolean;
  /** Now and then a tip in a speech bubble — only in the playful tone. */
  nyuTips: boolean;
  /** The tomato in the status bar. The palette commands work either way. */
  pomodoroButton: boolean;
  pomodoroFocusMinutes: number;
  pomodoroBreakMinutes: number;
  pomodoroLongBreakMinutes: number;
  /** A long break after this many focus rounds. */
  pomodoroLongEvery: number;

  /** Folded-away folders in the file tree, as absolute paths. */
  collapsedFolders: string[];

  /** Zen mode's text column, in characters of the editor font. */
  zenWidth: number;
  /** In zen mode, the caret line stays in the middle of the screen. */
  zenTypewriter: boolean;
  /** In zen mode, everything but the paragraph or block under the caret fades back. */
  zenFocusDim: boolean;
  /** Typewriter scrolling everywhere, not only in zen mode. */
  typewriterScrolling: boolean;
  /** Word count in the status bar, with a popover of the rest. */
  statusWordCount: boolean;
};

export const FONT_SIZE_MIN = 8;
export const FONT_SIZE_MAX = 36;
export const TAB_SIZES = [2, 4, 8] as const;
export const AUTOSAVE_CHOICES = [0, 30, 60, 300] as const;
/** Megabytes. 64 is the most the editor itself will load (`MAX_FILE_BYTES`). */
export const LARGE_FILE_CHOICES = [5, 10, 20, 50, 64] as const;
export const ZEN_WIDTH_MIN = 40;
export const ZEN_WIDTH_MAX = 160;
export const HISTORY_RETENTION_CHOICES = [7, 30, 90, 365] as const;
/** Minutes (and rounds) the Nyu-Pomodoro accepts, as [min, max]. */
export const POMODORO_LIMITS = {
  focus: [5, 120],
  break: [1, 60],
  longBreak: [5, 90],
  longEvery: [2, 8],
} as const;

/**
 * The monospace faces bundled with the app, plus whatever the system has.
 * JetBrains Mono comes from @uwusuite/design, Fira Code from @fontsource and
 * UwU Console is the app's own (`styles/fonts.css`). JetBrains Mono stays the
 * default; the other two are a choice.
 */
export const BUNDLED_FONTS = [
  'JetBrains Mono Variable',
  'Fira Code Variable',
  'UwU Console',
] as const;

/**
 * Faces that fall back to something other than the suite's mono stack. UwU
 * Console is narrower than JetBrains Mono, so a missing glyph should come from
 * the system's own monospace rather than jump to a wider bundled face.
 */
const FONT_FALLBACKS: Readonly<Record<string, string>> = {
  'UwU Console': 'ui-monospace, monospace',
};

/**
 * An editor font name as a CSS `font-family` value. A user font name goes
 * into a CSS string, so it may not carry quotes out — nor a newline, which
 * ends a CSS string just as surely and takes the rest of the rule with it.
 * `sanitize` strips control characters on the way in; this is the second
 * line of the same defence.
 */
export function editorFontStack(family: string, fallback = 'var(--uwu-mono)'): string {
  const safe = family.replace(/["\\;{}]|\p{Cc}/gu, '').trim();
  if (!safe) return fallback;
  return `"${safe}", ${FONT_FALLBACKS[safe] ?? fallback}`;
}

export type NyuMode = 'normal' | 'quiet' | 'off';

export type NyuPart = 'nyuCompanion' | 'nyuGimmicks' | 'nyuOccasions' | 'nyuLevels' | 'nyuTips';

/**
 * A Nyu switch as it acts under `nyuMode`: `off` turns every part off, `quiet`
 * the parts that speak up on their own (tips, gimmicks, cameos). Read Nyu's
 * switches through this, never `settings.nyuX` directly.
 */
export function nyuOn(settings: Settings, part: NyuPart): boolean {
  return !nyuLocked(settings, part) && settings[part];
}

/** Whether `nyuMode` overrides this switch, so the settings grey it out. */
export function nyuLocked(settings: Settings, part: NyuPart): boolean {
  if (settings.nyuMode === 'off') return true;
  return settings.nyuMode === 'quiet' && (part === 'nyuGimmicks' || part === 'nyuTips');
}

export const DEFAULT_SETTINGS: Settings = {
  language: 'system',
  // Dark by default, unlike its siblings: an editor is stared at for hours.
  theme: 'dark',
  editorTheme: 'uwu',
  contrast: 'system',
  motion: 'system',
  tone: 'playful',
  uiFont: 'uwu',

  fontFamily: 'JetBrains Mono Variable',
  fontSize: 14,
  lineHeight: 1.55,
  ligatures: false,

  tabSize: 2,
  insertSpaces: true,
  wrap: 'off',
  caretStyle: 'line',
  caretBlink: true,

  lineNumbers: true,
  minimap: false,
  indentGuides: true,
  highlightActiveLine: true,
  showWhitespace: false,
  printMargin: false,
  printMarginColumn: 100,
  bracketMatching: true,
  closeBrackets: true,
  autocomplete: true,
  highlightSelectionMatches: true,

  trimTrailingWhitespaceOnSave: false,
  ensureFinalNewlineOnSave: false,
  autosaveSeconds: 0,
  largeFileMb: 20,

  history: true,
  historyRetentionDays: 30,

  defaultEncoding: 'UTF-8',
  // What the platform's own tools write. A stored choice is kept as it was;
  // only a fresh install gets this.
  defaultEol: navigator.userAgent.includes('Windows') ? 'crlf' : 'lf',

  restoreSession: true,
  autoCheckUpdates: true,
  gitIndicators: true,
  gitGutter: true,
  sounds: false,
  soundVolume: 0.35,

  nyuMode: 'quiet',
  nyuCompanion: true,
  nyuGimmicks: true,
  nyuOccasions: true,
  nyuLevels: true,
  nyuTips: true,
  pomodoroButton: true,
  pomodoroFocusMinutes: 25,
  pomodoroBreakMinutes: 5,
  pomodoroLongBreakMinutes: 15,
  pomodoroLongEvery: 4,

  collapsedFolders: [],

  // A line of a printed book, give or take; the width prose is easiest to read at.
  zenWidth: 80,
  zenTypewriter: true,
  zenFocusDim: true,
  typewriterScrolling: false,
  statusWordCount: true,
};

const KEY = 'uwunotes.settings';

/** Stored values are checked one by one; anything unexpected falls back to its default. */
export function sanitize(raw: unknown): Settings {
  const input = typeof raw === 'object' && raw !== null ? (raw as Record<string, unknown>) : {};
  const d = DEFAULT_SETTINGS;
  const oneOf = <T>(value: unknown, allowed: readonly T[], fallback: T): T =>
    allowed.includes(value as T) ? (value as T) : fallback;
  const bool = (value: unknown, fallback: boolean) =>
    typeof value === 'boolean' ? value : fallback;
  const int = (value: unknown, min: number, max: number, fallback: number) =>
    typeof value === 'number' && Number.isFinite(value)
      ? Math.min(max, Math.max(min, Math.round(value)))
      : fallback;
  const num = (value: unknown, min: number, max: number, fallback: number) =>
    typeof value === 'number' && Number.isFinite(value)
      ? Math.min(max, Math.max(min, value))
      : fallback;
  const text = (value: unknown, fallback: string, max = 80) => {
    if (typeof value !== 'string') return fallback;
    // No name anybody typed holds a control character: the fields are
    // single-line `<input>`s, and HTML strips carriage returns and newlines
    // before React ever sees the value. One that arrived by hand-editing this
    // blob would end a CSS string mid-rule once `fontStack` quoted it, so it
    // dies at the boundary instead.
    const clean = value.replace(/\p{Cc}/gu, '').slice(0, max);
    return clean.trim() ? clean : fallback;
  };

  return {
    language: oneOf(input.language, ['system', 'de', 'en'] as const, d.language),
    theme: oneOf(input.theme, ['system', 'light', 'dark'] as const, d.theme),
    editorTheme: text(input.editorTheme, d.editorTheme, 40),
    contrast: oneOf(input.contrast, ['system', 'normal', 'high'] as const, d.contrast),
    motion: oneOf(input.motion, ['system', 'on', 'off'] as const, d.motion),
    tone: oneOf(input.tone, ['playful', 'neutral'] as const, d.tone),
    // An old or hand-edited value falls back to UwU Sans, the suite's default.
    uiFont: isFontChoice(input.uiFont) ? input.uiFont : d.uiFont,

    fontFamily: text(input.fontFamily, d.fontFamily),
    fontSize: int(input.fontSize, FONT_SIZE_MIN, FONT_SIZE_MAX, d.fontSize),
    lineHeight: num(input.lineHeight, 1, 3, d.lineHeight),
    ligatures: bool(input.ligatures, d.ligatures),

    tabSize: int(input.tabSize, 1, 16, d.tabSize),
    insertSpaces: bool(input.insertSpaces, d.insertSpaces),
    wrap: oneOf(input.wrap, ['off', 'window'] as const, d.wrap),
    caretStyle: oneOf(input.caretStyle, ['line', 'block', 'underline'] as const, d.caretStyle),
    caretBlink: bool(input.caretBlink, d.caretBlink),

    lineNumbers: bool(input.lineNumbers, d.lineNumbers),
    minimap: bool(input.minimap, d.minimap),
    indentGuides: bool(input.indentGuides, d.indentGuides),
    highlightActiveLine: bool(input.highlightActiveLine, d.highlightActiveLine),
    showWhitespace: bool(input.showWhitespace, d.showWhitespace),
    printMargin: bool(input.printMargin, d.printMargin),
    printMarginColumn: int(input.printMarginColumn, 20, 400, d.printMarginColumn),
    bracketMatching: bool(input.bracketMatching, d.bracketMatching),
    closeBrackets: bool(input.closeBrackets, d.closeBrackets),
    autocomplete: bool(input.autocomplete, d.autocomplete),
    highlightSelectionMatches: bool(input.highlightSelectionMatches, d.highlightSelectionMatches),

    trimTrailingWhitespaceOnSave: bool(
      input.trimTrailingWhitespaceOnSave,
      d.trimTrailingWhitespaceOnSave,
    ),
    ensureFinalNewlineOnSave: bool(input.ensureFinalNewlineOnSave, d.ensureFinalNewlineOnSave),
    autosaveSeconds: oneOf(input.autosaveSeconds, AUTOSAVE_CHOICES, d.autosaveSeconds),
    largeFileMb: oneOf(input.largeFileMb, LARGE_FILE_CHOICES, d.largeFileMb),

    history: bool(input.history, d.history),
    historyRetentionDays: oneOf(
      input.historyRetentionDays,
      HISTORY_RETENTION_CHOICES,
      d.historyRetentionDays,
    ),

    defaultEncoding: text(input.defaultEncoding, d.defaultEncoding, 40),
    defaultEol: oneOf(input.defaultEol, ['lf', 'crlf'] as const, d.defaultEol),

    restoreSession: bool(input.restoreSession, d.restoreSession),
    autoCheckUpdates: bool(input.autoCheckUpdates, d.autoCheckUpdates),
    gitIndicators: bool(input.gitIndicators, d.gitIndicators),
    gitGutter: bool(input.gitGutter, d.gitGutter),
    sounds: bool(input.sounds, d.sounds),
    soundVolume: num(input.soundVolume, 0, 1, d.soundVolume),

    nyuMode: oneOf(input.nyuMode, ['normal', 'quiet', 'off'] as const, d.nyuMode),
    nyuCompanion: bool(input.nyuCompanion, d.nyuCompanion),
    nyuGimmicks: bool(input.nyuGimmicks, d.nyuGimmicks),
    nyuOccasions: bool(input.nyuOccasions, d.nyuOccasions),
    nyuLevels: bool(input.nyuLevels, d.nyuLevels),
    nyuTips: bool(input.nyuTips, d.nyuTips),
    pomodoroButton: bool(input.pomodoroButton, d.pomodoroButton),
    pomodoroFocusMinutes: int(
      input.pomodoroFocusMinutes,
      POMODORO_LIMITS.focus[0],
      POMODORO_LIMITS.focus[1],
      d.pomodoroFocusMinutes,
    ),
    pomodoroBreakMinutes: int(
      input.pomodoroBreakMinutes,
      POMODORO_LIMITS.break[0],
      POMODORO_LIMITS.break[1],
      d.pomodoroBreakMinutes,
    ),
    pomodoroLongBreakMinutes: int(
      input.pomodoroLongBreakMinutes,
      POMODORO_LIMITS.longBreak[0],
      POMODORO_LIMITS.longBreak[1],
      d.pomodoroLongBreakMinutes,
    ),
    pomodoroLongEvery: int(
      input.pomodoroLongEvery,
      POMODORO_LIMITS.longEvery[0],
      POMODORO_LIMITS.longEvery[1],
      d.pomodoroLongEvery,
    ),

    collapsedFolders: Array.isArray(input.collapsedFolders)
      ? input.collapsedFolders
          .filter((path): path is string => typeof path === 'string')
          .map((path) => path.slice(0, 400))
          .slice(0, 500)
      : [],

    zenWidth: int(input.zenWidth, ZEN_WIDTH_MIN, ZEN_WIDTH_MAX, d.zenWidth),
    zenTypewriter: bool(input.zenTypewriter, d.zenTypewriter),
    zenFocusDim: bool(input.zenFocusDim, d.zenFocusDim),
    typewriterScrolling: bool(input.typewriterScrolling, d.typewriterScrolling),
    statusWordCount: bool(input.statusWordCount, d.statusWordCount),
  };
}

function load(): Settings {
  try {
    const raw = window.localStorage.getItem(KEY);
    return sanitize(raw ? JSON.parse(raw) : {});
  } catch {
    return DEFAULT_SETTINGS;
  }
}

let current = load();
const listeners = new Set<() => void>();

export function getSettings(): Settings {
  return current;
}

export function updateSettings(patch: Partial<Settings>) {
  current = sanitize({ ...current, ...patch });
  try {
    window.localStorage.setItem(KEY, JSON.stringify(current));
  } catch {
    // Private storage can be unavailable; the change still holds for this run.
  }
  for (const listener of listeners) listener();
}

export function resetSettings() {
  current = DEFAULT_SETTINGS;
  try {
    window.localStorage.removeItem(KEY);
  } catch {
    // Same as above: the reset still holds for this run.
  }
  for (const listener of listeners) listener();
}

export function subscribeSettings(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function useSettings(): Settings {
  return useSyncExternalStore(subscribeSettings, getSettings, getSettings);
}

/** The app's own version, for the About box and the session file. */
export const APP_VERSION: string = pkg.version;

const darkQuery = () => window.matchMedia(QUERIES.dark);
const contrastQuery = () => window.matchMedia(QUERIES.contrast);
const reducedQuery = () => window.matchMedia(QUERIES.reducedMotion);

/** Theme, contrast and motion as they apply right now, by setting and system. */
function resolved(settings: Settings = current) {
  return resolveAppearance(
    { theme: settings.theme, contrast: settings.contrast, motion: settings.motion },
    {
      dark: darkQuery().matches,
      contrast: contrastQuery().matches,
      reducedMotion: reducedQuery().matches,
    },
  );
}

/** Whether animations should play right now, by setting and system. */
export function motionAllowed(settings: Settings = current): boolean {
  return resolved(settings).motion === 'full';
}

/** Whether the dark palette applies right now, by setting and system. */
export function darkActive(settings: Settings = current): boolean {
  return resolved(settings).theme === 'dark';
}

/**
 * Puts theme, contrast, motion, language and the interface font on `<html>`,
 * now and whenever the setting or the system changes — through the suite's
 * `applyAppearance()` and `applyUiFont()` from @uwusuite/design, so the
 * attributes mean what they mean in every other app. Called once from
 * `main.tsx` before React mounts, so the first paint is already the right
 * colour; outside React because the editor's own code reads it too.
 */
export function applyAppearance() {
  const apply = () => {
    applyToRoot(resolved());
    document.documentElement.lang = language(current);
    applyUiFont(current.uiFont);
  };
  apply();
  subscribeSettings(apply);
  darkQuery().addEventListener('change', apply);
  contrastQuery().addEventListener('change', apply);
  reducedQuery().addEventListener('change', apply);
}
