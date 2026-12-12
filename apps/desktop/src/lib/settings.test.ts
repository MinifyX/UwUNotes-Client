/**
 * The settings validator.
 *
 * `sanitize()` is the only thing standing between `uwunotes.settings` — a JSON
 * string in the page's storage, which anyone can open and edit — and an editor
 * that tries to render text at a font size of `"big"`. Its promise is absolute:
 * whatever goes in, a complete and usable {@link Settings} comes out. So these
 * tests hand it the things a person would never write on purpose and check
 * every field, rather than the three that looked interesting.
 */

import { beforeEach, describe, expect, it } from 'vitest';
import {
  AUTOSAVE_CHOICES,
  BUNDLED_FONTS,
  DEFAULT_SETTINGS,
  editorFontStack,
  FONT_SIZE_MAX,
  FONT_SIZE_MIN,
  getSettings,
  nyuOn,
  POMODORO_LIMITS,
  resetSettings,
  sanitize,
  updateSettings,
  ZEN_WIDTH_MAX,
  ZEN_WIDTH_MIN,
} from './settings';

beforeEach(() => {
  window.localStorage.clear();
  resetSettings();
});

describe('sanitising nonsense', () => {
  it('takes anything that is not an object as nothing stored at all', () => {
    expect(sanitize(null)).toEqual(DEFAULT_SETTINGS);
    expect(sanitize(undefined)).toEqual(DEFAULT_SETTINGS);
    expect(sanitize('everything, please')).toEqual(DEFAULT_SETTINGS);
    expect(sanitize(42)).toEqual(DEFAULT_SETTINGS);
    expect(sanitize([])).toEqual(DEFAULT_SETTINGS);
  });

  it('falls back field by field when every one of them is the wrong type', () => {
    const garbage = {
      language: 7,
      theme: null,
      editorTheme: 0,
      motion: [],
      tone: {},
      uiFont: 3,
      fontFamily: 12,
      fontSize: 'big',
      lineHeight: 'tall',
      ligatures: 'yes',
      tabSize: null,
      insertSpaces: 1,
      wrap: 0,
      caretStyle: false,
      caretBlink: 'on',
      lineNumbers: 'true',
      minimap: 'false',
      indentGuides: [],
      highlightActiveLine: {},
      showWhitespace: 3,
      printMargin: 'maybe',
      printMarginColumn: '100',
      bracketMatching: null,
      closeBrackets: undefined,
      autocomplete: 'sometimes',
      highlightSelectionMatches: 0,
      trimTrailingWhitespaceOnSave: 'no',
      ensureFinalNewlineOnSave: 1,
      autosaveSeconds: 'never',
      defaultEncoding: 5,
      defaultEol: 'nel',
      restoreSession: 'always',
      gitIndicators: [],
      gitGutter: {},
      sounds: 'loud',
      soundVolume: 'quiet',
      collapsedFolders: 'C:/one',
      zenWidth: 'wide',
      zenTypewriter: 'on',
      zenFocusDim: 1,
      typewriterScrolling: null,
      statusWordCount: 'yes',
    };

    expect(sanitize(garbage)).toEqual(DEFAULT_SETTINGS);
  });

  it('takes a number that is not one as no number at all', () => {
    const settings = sanitize({ fontSize: Number.NaN, soundVolume: Number.POSITIVE_INFINITY });

    expect(settings.fontSize).toBe(DEFAULT_SETTINGS.fontSize);
    expect(settings.soundVolume).toBe(DEFAULT_SETTINGS.soundVolume);
  });

  it('pulls a number outside its range back into it', () => {
    const huge = sanitize({
      fontSize: 9000,
      lineHeight: 40,
      tabSize: 64,
      printMarginColumn: 5000,
      soundVolume: 12,
    });
    const tiny = sanitize({
      fontSize: -20,
      lineHeight: 0,
      tabSize: 0,
      printMarginColumn: 1,
      soundVolume: -12,
    });

    expect(huge).toMatchObject({
      fontSize: FONT_SIZE_MAX,
      lineHeight: 3,
      tabSize: 16,
      printMarginColumn: 400,
      soundVolume: 1,
    });
    expect(tiny).toMatchObject({
      fontSize: FONT_SIZE_MIN,
      lineHeight: 1,
      tabSize: 1,
      printMarginColumn: 20,
      soundVolume: 0,
    });
  });

  it('rounds a font size somebody typed a fraction into', () => {
    expect(sanitize({ fontSize: 14.6 }).fontSize).toBe(15);
    expect(sanitize({ tabSize: 3.2 }).tabSize).toBe(3);
  });

  it('falls back when a choice is not one of the choices', () => {
    const settings = sanitize({
      theme: 'neon',
      language: 'fr',
      motion: 'fast',
      tone: 'stern',
      uiFont: 'Comic Sans',
      wrap: 'column',
      caretStyle: 'beam',
      defaultEol: 'cr',
      // A real number, but not one of the offered intervals.
      autosaveSeconds: 45,
    });

    expect(settings).toMatchObject({
      theme: DEFAULT_SETTINGS.theme,
      language: DEFAULT_SETTINGS.language,
      motion: DEFAULT_SETTINGS.motion,
      tone: DEFAULT_SETTINGS.tone,
      uiFont: DEFAULT_SETTINGS.uiFont,
      wrap: DEFAULT_SETTINGS.wrap,
      caretStyle: DEFAULT_SETTINGS.caretStyle,
      defaultEol: DEFAULT_SETTINGS.defaultEol,
      autosaveSeconds: DEFAULT_SETTINGS.autosaveSeconds,
    });
    expect(AUTOSAVE_CHOICES).toContain(settings.autosaveSeconds);
  });

  it('keeps the interface font apart from the editor font', () => {
    expect(DEFAULT_SETTINGS.uiFont).toBe('uwu');
    const settings = sanitize({ uiFont: 'rubik', fontFamily: 'Cascadia Code' });
    expect(settings.uiFont).toBe('rubik');
    expect(settings.fontFamily).toBe('Cascadia Code');
    // Stored before there was an interface font: the editor font stays as it was.
    expect(sanitize({ fontFamily: 'Fira Code Variable' })).toMatchObject({
      uiFont: 'uwu',
      fontFamily: 'Fira Code Variable',
    });
  });

  it('offers UwU Console as a bundled editor font, not as the default', () => {
    expect(BUNDLED_FONTS).toContain('UwU Console');
    expect(DEFAULT_SETTINGS.fontFamily).toBe('JetBrains Mono Variable');
    const settings = sanitize({ fontFamily: 'UwU Console' });
    expect(settings.fontFamily).toBe('UwU Console');
    // An editor font only: the interface font stays where it was.
    expect(settings.uiFont).toBe(DEFAULT_SETTINGS.uiFont);
    expect(sanitize({ uiFont: 'UwU Console' }).uiFont).toBe('uwu');
  });

  it('gives UwU Console the system monospace as fallback', () => {
    expect(editorFontStack('UwU Console')).toBe('"UwU Console", ui-monospace, monospace');
    expect(editorFontStack('JetBrains Mono Variable')).toBe(
      '"JetBrains Mono Variable", var(--uwu-mono)',
    );
  });

  it('takes a blank name as no name', () => {
    expect(sanitize({ fontFamily: '   ' }).fontFamily).toBe(DEFAULT_SETTINGS.fontFamily);
    expect(sanitize({ editorTheme: '' }).editorTheme).toBe(DEFAULT_SETTINGS.editorTheme);
  });

  it('strips the control characters a font name could hide', () => {
    // The field is a single-line `<input>`, which cannot produce a newline —
    // but this blob is a file on disk, and a newline here ends the CSS string
    // `editor/setup.ts` wraps the name in, taking the rest of the typography
    // rule and the rule after it with it.
    expect(sanitize({ fontFamily: 'Cascadia\nMono' }).fontFamily).toBe('CascadiaMono');
    expect(sanitize({ fontFamily: 'a\r\nx' }).fontFamily).toBe('ax');
    expect(sanitize({ fontFamily: '\n\n' }).fontFamily).toBe(DEFAULT_SETTINGS.fontFamily);
    // Names people really have keep working, umlauts and CJK included.
    expect(sanitize({ fontFamily: 'MS ゴシック' }).fontFamily).toBe('MS ゴシック');
    expect(sanitize({ fontFamily: 'JetBrains Mono NL' }).fontFamily).toBe('JetBrains Mono NL');
  });

  it('cuts a list of collapsed folders down to something a tree can hold', () => {
    const folders = Array.from({ length: 2_000 }, (_, index) => `C:/project/${index}`);

    const settings = sanitize({ collapsedFolders: [...folders, 42, null, { path: 'x' }] });

    expect(settings.collapsedFolders).toHaveLength(500);
    expect(settings.collapsedFolders[0]).toBe('C:/project/0');
  });

  it('cuts a single absurd path down as well', () => {
    const settings = sanitize({ collapsedFolders: ['C:/'.padEnd(5_000, 'x')] });

    expect(settings.collapsedFolders[0]).toHaveLength(400);
  });

  it('leaves settings that are already good exactly as they are', () => {
    const chosen = {
      ...DEFAULT_SETTINGS,
      theme: 'light' as const,
      fontSize: 18,
      lineHeight: 1.8,
      tabSize: 4,
      wrap: 'window' as const,
      autosaveSeconds: 60,
      collapsedFolders: ['C:/project/src'],
    };

    expect(sanitize(chosen)).toEqual(chosen);
  });
});

describe('zen mode and the word count', () => {
  it('keeps the zen column between a narrow note and a wide screen', () => {
    expect(sanitize({ zenWidth: 10 }).zenWidth).toBe(ZEN_WIDTH_MIN);
    expect(sanitize({ zenWidth: 9000 }).zenWidth).toBe(ZEN_WIDTH_MAX);
    expect(sanitize({ zenWidth: 72.4 }).zenWidth).toBe(72);
    expect(sanitize({ zenWidth: Number.NaN }).zenWidth).toBe(DEFAULT_SETTINGS.zenWidth);
  });

  it('starts with the calm defaults: typewriter and dimming in zen, word count on', () => {
    const fresh = sanitize({});
    expect(fresh.zenTypewriter).toBe(true);
    expect(fresh.zenFocusDim).toBe(true);
    expect(fresh.typewriterScrolling).toBe(false);
    expect(fresh.statusWordCount).toBe(true);
  });

  it('keeps switched-off values switched off', () => {
    const off = sanitize({ zenTypewriter: false, zenFocusDim: false, statusWordCount: false });
    expect(off.zenTypewriter).toBe(false);
    expect(off.zenFocusDim).toBe(false);
    expect(off.statusWordCount).toBe(false);
  });
});

describe('the stored settings', () => {
  it('sanitises what it is asked to store, not only what it reads', () => {
    updateSettings({ fontSize: 9000 });

    expect(getSettings().fontSize).toBe(FONT_SIZE_MAX);
    expect(JSON.parse(window.localStorage.getItem('uwunotes.settings') ?? '{}')).toMatchObject({
      fontSize: FONT_SIZE_MAX,
    });
  });

  it('goes back to the defaults and forgets what was stored', () => {
    updateSettings({ fontSize: 20 });

    resetSettings();

    expect(getSettings()).toEqual(DEFAULT_SETTINGS);
    expect(window.localStorage.getItem('uwunotes.settings')).toBeNull();
  });
});

describe('the Nyu group', () => {
  it('keeps switches boolean and the Pomodoro inside its limits', () => {
    const settings = sanitize({
      nyuCompanion: 'yes',
      nyuLevels: false,
      pomodoroFocusMinutes: 0,
      pomodoroBreakMinutes: 9000,
      pomodoroLongBreakMinutes: 'long',
      pomodoroLongEvery: 3.6,
    });
    expect(settings.nyuCompanion).toBe(DEFAULT_SETTINGS.nyuCompanion);
    expect(settings.nyuLevels).toBe(false);
    expect(settings.pomodoroFocusMinutes).toBe(POMODORO_LIMITS.focus[0]);
    expect(settings.pomodoroBreakMinutes).toBe(POMODORO_LIMITS.break[1]);
    expect(settings.pomodoroLongBreakMinutes).toBe(DEFAULT_SETTINGS.pomodoroLongBreakMinutes);
    expect(settings.pomodoroLongEvery).toBe(4);
  });

  it('lets the mode override the switches without losing them', () => {
    expect(sanitize({ nyuMode: 'loud' }).nyuMode).toBe('quiet');
    const normal = sanitize({ nyuMode: 'normal' });
    expect(nyuOn(normal, 'nyuTips')).toBe(true);
    const quiet = sanitize({ nyuMode: 'quiet' });
    expect(nyuOn(quiet, 'nyuCompanion')).toBe(true);
    expect(nyuOn(quiet, 'nyuTips')).toBe(false);
    expect(nyuOn(quiet, 'nyuGimmicks')).toBe(false);
    expect(quiet.nyuTips).toBe(true);
    const off = sanitize({ nyuMode: 'off' });
    expect(nyuOn(off, 'nyuCompanion')).toBe(false);
    expect(nyuOn(off, 'nyuLevels')).toBe(false);
  });
});
