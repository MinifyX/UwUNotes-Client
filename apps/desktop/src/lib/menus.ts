/**
 * What is in the menu row, as data.
 *
 * Almost every entry is a command from `lib/commands.ts`, looked up by id, so
 * its label, its shortcut and whether it is greyed out come from the one place
 * that also feeds the palette and the keyboard. The few entries that are not
 * commands — a recent file, a language under its letter — are built here
 * because they are lists, and a command per recent file would be a command
 * that vanishes when the list changes.
 *
 * Every list is a function, called when its menu opens: what is ticked, what
 * is greyed and which files are recent is always read at that moment.
 */

import { allCommands, NYU_MODES, NYU_SWITCHES, runCommand, type Command } from './commands';
import { getCompare } from './compare';
import { getMeta, patchMeta } from './documents';
import { ENCODINGS, EOLS, eolName, encodingGroupName, type EncodingGroup } from './encodings';
import { openPaths, reopenWithEncoding, setDocEncoding, setDocEol } from './files';
import { sidebarOpen } from './chrome';
import { HASH_ALGORITHMS } from './hash-tool';
import { N_, t } from './i18n';
import { getPomodoro } from './nyu-pomodoro';
import { paneCount } from './layout';
import { previewOpen } from './preview';
import { getSettings } from './settings';
import { updatesAvailableInApp } from './updates';
import { activeDocId, forgetRecents, getWorkspace } from './workspace';
import { zenActive } from './zen';
import { LANGUAGES, PLAIN_TEXT, resolveLanguage } from '../editor/languages';
import { applyDocLanguage } from '../editor/setup';
import { allPlugins, pluginEnabled } from '../editor/extensions/registry';

export type MenuEntry =
  | {
      kind: 'item';
      id: string;
      label: string;
      shortcut?: string;
      /** A longer text for the tooltip — the full path of a recent file. */
      hint?: string;
      disabled?: boolean;
      /** A tick in the gutter; `undefined` means the entry is not a toggle. */
      checked?: boolean;
      run: () => void;
    }
  | { kind: 'separator'; id: string }
  | { kind: 'submenu'; id: string; label: string; disabled?: boolean; items: () => MenuEntry[] };

export type TopMenu = { id: string; label: () => string; items: () => MenuEntry[] };

/** How many recent files the Open submenu lists. The workspace keeps twenty. */
const RECENT_SHOWN = 15;

let separators = 0;
function separator(): MenuEntry {
  separators += 1;
  return { kind: 'separator', id: `separator-${separators}` };
}

/**
 * A command as a menu entry. `label` overrides the palette title where the
 * menu wants a shorter one ("Speichern unter…" rather than the palette's
 * group-qualified wording); `checked` turns it into a toggle.
 */
function command(
  id: string,
  options: { label?: string; checked?: boolean } = {},
  commands: Command[] = allCommands(),
): MenuEntry {
  const found = commands.find((entry) => entry.id === id);
  if (!found)
    return { kind: 'item', id, label: options.label ?? id, disabled: true, run: () => undefined };
  return {
    kind: 'item',
    id,
    label: options.label ?? found.title(),
    shortcut: found.shortcut,
    checked: options.checked,
    disabled: found.enabled ? !found.enabled() : false,
    run: () => runCommand(id),
  };
}

/* ── Datei ─────────────────────────────────────────────── */

function recentFiles(): MenuEntry[] {
  const recent = getWorkspace().recentFiles.slice(0, RECENT_SHOWN);
  if (recent.length === 0) {
    return [
      {
        kind: 'item',
        id: 'recent-none',
        label: t('Noch keine Dateien geöffnet'),
        disabled: true,
        run: () => undefined,
      },
    ];
  }
  return [
    ...recent.map((path, index): MenuEntry => ({
      kind: 'item',
      id: `recent-${index}`,
      // The name first, because that is what people scan for; the folder
      // is in the tooltip for the two files that are both called index.ts.
      label: `${index < 9 ? `${index + 1}  ` : ''}${path.split(/[\\/]/).filter(Boolean).pop() ?? path}`,
      hint: path,
      run: () => void openPaths([path]),
    })),
    separator(),
    {
      kind: 'item',
      id: 'recent-clear',
      label: t('Liste leeren'),
      run: forgetRecents,
    },
  ];
}

function fileMenu(): MenuEntry[] {
  const commands = allCommands();
  const c = (id: string, label?: string) => command(id, { label }, commands);
  return [
    c('file.new', t('Neu')),
    {
      kind: 'submenu',
      id: 'file.openMenu',
      label: t('Öffnen'),
      items: () => [
        c('file.open', t('Datei öffnen…')),
        separator(),
        {
          kind: 'item',
          id: 'recent-title',
          label: t('Zuletzt geöffnet'),
          disabled: true,
          run: () => undefined,
        },
        ...recentFiles(),
      ],
    },
    c('file.openFolder', t('Ordner öffnen…')),
    separator(),
    c('file.save', t('Speichern')),
    c('file.saveAs', t('Speichern unter…')),
    c('file.saveCopyAs', t('Kopie speichern unter…')),
    c('file.saveAll', t('Alle offenen Dateien speichern')),
    separator(),
    c('file.rename', t('Umbenennen…')),
    c('file.print', t('Drucken…')),
    separator(),
    c('history.show'),
    c('history.snapshot'),
    separator(),
    c('file.close', t('Schließen')),
    c('file.closeAll', t('Alle offenen Dateien schließen')),
    c('file.reopenClosed'),
    c('notes.showTrash', t('Papierkorb anzeigen')),
    c('notes.emptyTrash', t('Papierkorb leeren…')),
  ];
}

/* ── Suchen ────────────────────────────────────────────── */

function searchMenu(): MenuEntry[] {
  const commands = allCommands();
  const c = (id: string, label?: string) => command(id, { label }, commands);
  return [
    c('find.find', t('Suchen…')),
    c('find.replace', t('Ersetzen…')),
    c('find.inFiles', t('In Dateien suchen…')),
    c('find.allInDoc'),
    c('find.allInOpen'),
    separator(),
    c('find.gotoLine'),
    separator(),
    // Where Notepad++ keeps them, so the hands that know F2 find the rest too.
    {
      kind: 'submenu',
      id: 'search.bookmarksMenu',
      label: t('Lesezeichen'),
      items: () => [
        c('bookmark.toggle'),
        c('bookmark.next'),
        c('bookmark.previous'),
        c('bookmark.clear'),
        separator(),
        c('bookmark.copyLines'),
        c('bookmark.deleteLines'),
        separator(),
        c('bookmark.showList', t('Alle Lesezeichen anzeigen')),
      ],
    },
  ];
}

/* ── Ansicht ───────────────────────────────────────────── */

function viewMenu(): MenuEntry[] {
  const commands = allCommands();
  const settings = getSettings();
  const compare = getCompare();
  const panes = paneCount(getWorkspace().layout);
  const c = (id: string, options: { label?: string; checked?: boolean } = {}) =>
    command(id, options, commands);
  return [
    c('view.toggleWrap', {
      label: t('Automatischer Zeilenumbruch'),
      checked: settings.wrap !== 'off',
    }),
    separator(),
    c('view.toggleLineNumbers', { label: t('Zeilennummern'), checked: settings.lineNumbers }),
    c('view.toggleWhitespace', {
      label: t('Leerzeichen anzeigen'),
      checked: settings.showWhitespace,
    }),
    c('view.toggleMinimap', { label: t('Minimap'), checked: settings.minimap }),
    c('view.toggleSidebar', { label: t('Seitenleiste'), checked: sidebarOpen() }),
    c('view.showOutline'),
    c('markdown.togglePreview', {
      label: t('Markdown-Vorschau'),
      checked: previewOpen(activeDocId()),
    }),
    separator(),
    c('view.zen', { label: t('Zen-Modus'), checked: zenActive() }),
    c('view.toggleTypewriter', {
      label: t('Schreibmaschinen-Scrollen'),
      checked: settings.typewriterScrolling,
    }),
    c('notes.show', { label: t('Notizbuch') }),
    separator(),
    {
      kind: 'submenu',
      id: 'view.columnsMenu',
      label: t('Nebeneinander'),
      items: () => [
        c('view.columns1', { checked: panes === 1 }),
        c('view.columns2', { checked: panes === 2 }),
        c('view.columns3', { checked: panes === 3 }),
        separator(),
        c('view.splitRight'),
        c('view.splitDown'),
        c('view.closePane'),
      ],
    },
    separator(),
    c('view.compare', { label: t('Zwei Dateien vergleichen'), checked: compare.active }),
    c('view.compareSyncScroll', { checked: compare.active && compare.syncScroll }),
    c('view.nextDifference'),
    c('view.previousDifference'),
    separator(),
    c('view.zoomIn'),
    c('view.zoomOut'),
    c('view.zoomReset'),
  ];
}

/* ── Codierung ─────────────────────────────────────────── */

const GROUP_ORDER: EncodingGroup[] = [
  'western',
  'central',
  'cyrillic',
  'greek',
  'turkish',
  'baltic',
  'eastAsian',
];

/**
 * One entry per encoding, grouped under a greyed heading. Used twice: "save
 * as this" ticks the file's encoding, "read again as this" ticks nothing.
 */
function encodingEntries(
  prefix: string,
  groups: readonly EncodingGroup[],
  current: string | null,
  run: (label: string) => void,
): MenuEntry[] {
  const entries: MenuEntry[] = [];
  for (const group of groups) {
    const members = ENCODINGS.filter((entry) => entry.group === group);
    if (members.length === 0) continue;
    if (entries.length > 0) entries.push(separator());
    entries.push({
      kind: 'item',
      id: `${prefix}-heading-${group}`,
      label: encodingGroupName(group),
      disabled: true,
      run: () => undefined,
    });
    for (const entry of members) {
      entries.push({
        kind: 'item',
        id: `${prefix}-${entry.label}`,
        label: entry.name,
        checked: current === null ? undefined : current === entry.label,
        run: () => run(entry.label),
      });
    }
  }
  return entries;
}

function encodingMenu(): MenuEntry[] {
  const id = activeDocId();
  const meta = id ? getMeta(id) : undefined;
  if (!id || !meta) {
    return [
      {
        kind: 'item',
        id: 'encoding-none',
        label: t('Keine Datei offen'),
        disabled: true,
        run: () => undefined,
      },
    ];
  }
  const write = (label: string) => setDocEncoding(id, label);
  const unicode = ENCODINGS.filter((entry) => entry.group === 'unicode');
  return [
    {
      kind: 'item',
      id: 'encoding-current',
      label: t('Aktuell: {encoding}', {
        encoding: `${ENCODINGS.find((entry) => entry.label === meta.encoding)?.name ?? meta.encoding}${meta.bom ? ` ${t('mit BOM')}` : ''}`,
      }),
      disabled: true,
      run: () => undefined,
    },
    separator(),
    ...unicode.map((entry): MenuEntry => ({
      kind: 'item',
      id: `encoding-write-${entry.label}`,
      label: t('Kodieren in {encoding}', { encoding: entry.name }),
      checked: meta.encoding === entry.label,
      run: () => write(entry.label),
    })),
    {
      kind: 'submenu',
      id: 'encoding-more',
      label: t('Weitere Zeichensätze'),
      items: () => encodingEntries('encoding-write', GROUP_ORDER, meta.encoding, write),
    },
    {
      kind: 'item',
      id: 'encoding-bom',
      label: t('Byte-Order-Mark (BOM)'),
      checked: meta.bom,
      run: () => patchMeta(id, { bom: !meta.bom }),
    },
    separator(),
    {
      kind: 'submenu',
      id: 'encoding-reopen',
      label: t('Neu öffnen mit'),
      disabled: !meta.path,
      items: () =>
        encodingEntries('encoding-reopen', ['unicode', ...GROUP_ORDER], null, (label) => {
          void reopenWithEncoding(id, label);
        }),
    },
    separator(),
    {
      kind: 'submenu',
      id: 'encoding-eol',
      label: t('Zeilenenden'),
      items: () =>
        EOLS.map((eol): MenuEntry => ({
          kind: 'item',
          id: `eol-${eol}`,
          label: eolName(eol),
          checked: meta.eol === eol,
          run: () => setDocEol(id, eol),
        })),
    },
  ];
}

/* ── Sprache ───────────────────────────────────────────── */

/** The letter a language is filed under: A–Z, and `#` for the rest. */
export function languageInitial(name: string): string {
  const first = name.trim().charAt(0).toUpperCase();
  return /^[A-Z]$/.test(first) ? first : '#';
}

/** Languages by initial, each group sorted by name, the groups A to Z. */
export function languagesByInitial(
  entries: readonly { id: string; name: string }[],
): [string, { id: string; name: string }[]][] {
  const groups = new Map<string, { id: string; name: string }[]>();
  for (const entry of entries) {
    const letter = languageInitial(entry.name);
    const group = groups.get(letter) ?? [];
    group.push(entry);
    groups.set(letter, group);
  }
  for (const group of groups.values()) {
    group.sort((a, b) => a.name.localeCompare(b.name, 'en', { sensitivity: 'base' }));
  }
  return [...groups.entries()].sort(([a], [b]) =>
    a === '#' ? 1 : b === '#' ? -1 : a.localeCompare(b),
  );
}

function languageMenu(): MenuEntry[] {
  const id = activeDocId();
  const meta = id ? getMeta(id) : undefined;
  const current = meta ? (resolveLanguage(meta)?.id ?? PLAIN_TEXT.id) : null;
  const set = (languageId: string | null) => {
    if (!id) return;
    patchMeta(id, { languageOverride: languageId });
    void applyDocLanguage(id);
  };
  const disabled = !id;
  // One entry per id: the bundled list repeats a few first-class languages
  // under another name (JSX, TSX), and two menu items with one id would light
  // up together.
  const ids = new Set<string>([PLAIN_TEXT.id]);
  const programming = LANGUAGES.filter((entry) => !ids.has(entry.id) && ids.add(entry.id));
  return [
    {
      kind: 'item',
      id: 'language-auto',
      label: t('Automatisch erkennen'),
      disabled,
      checked: meta ? meta.languageOverride === null : undefined,
      run: () => set(null),
    },
    {
      kind: 'item',
      id: 'language-text',
      label: t('Normaler Text'),
      disabled,
      checked: current === PLAIN_TEXT.id,
      run: () => set(PLAIN_TEXT.id),
    },
    separator(),
    ...languagesByInitial(programming).map(([letter, group]): MenuEntry => ({
      kind: 'submenu',
      id: `language-letter-${letter}`,
      label: letter,
      disabled,
      items: () =>
        group.map((entry): MenuEntry => ({
          kind: 'item',
          id: `language-${entry.id}`,
          label: entry.name,
          checked: current === entry.id,
          run: () => set(entry.id),
        })),
    })),
  ];
}

/* ── Einstellungen ─────────────────────────────────────── */

function settingsMenu(): MenuEntry[] {
  const commands = allCommands();
  const c = (id: string, label?: string) => command(id, { label }, commands);
  return [
    c('app.settings', t('Einstellungen…')),
    c('app.palette', t('Befehlspalette…')),
    c('app.importNpp', t('Aus Notepad++ übernehmen…')),
    separator(),
    ...(updatesAvailableInApp() ? [c('app.checkUpdates', t('Nach Updates suchen…'))] : []),
    c('app.about'),
  ];
}

/* ── Werkzeuge ─────────────────────────────────────────── */

function toolsMenu(): MenuEntry[] {
  const commands = allCommands();
  const c = (id: string, label?: string) => command(id, { label }, commands);
  return [
    ...HASH_ALGORITHMS.map((algorithm): MenuEntry => ({
      kind: 'submenu',
      id: `tools-hash-${algorithm.id}`,
      label: algorithm.name,
      items: () => [
        c(`tools.hash.${algorithm.id}.text`, t('Erzeugen…')),
        c(`tools.hash.${algorithm.id}.files`, t('Aus Dateien erzeugen…')),
        c(`tools.hash.${algorithm.id}.selection`, t('Aus Auswahl in die Zwischenablage')),
      ],
    })),
    separator(),
    {
      kind: 'submenu',
      id: 'tools-macros',
      label: t('Makros'),
      items: () => [
        c('macro.toggleRecording'),
        c('macro.playLast'),
        c('macro.playLastTimes'),
        c('macro.playToEnd'),
        separator(),
        c('macro.manage'),
      ],
    },
  ];
}

/* ── Plugins ───────────────────────────────────────────── */

/**
 * Where Notepad++ users look for them: one submenu per switched-on plugin,
 * then the way to switch them.
 */
function pluginsMenu(): MenuEntry[] {
  const commands = allCommands();
  const byId = new Map(commands.map((entry) => [entry.id, entry]));
  const submenus = allPlugins()
    .filter((plugin) => pluginEnabled(plugin.id) && (plugin.commands?.length ?? 0) > 0)
    .map((plugin): MenuEntry => ({
      kind: 'submenu',
      id: `plugins-${plugin.id}`,
      label: t(plugin.name),
      items: () =>
        (plugin.commands ?? [])
          .filter((entry) => byId.has(entry.id))
          .map((entry): MenuEntry => ({
            kind: 'item',
            id: entry.id,
            label: entry.title(),
            shortcut: byId.get(entry.id)?.shortcut,
            run: () => runCommand(entry.id),
          })),
    }));
  return [
    ...submenus,
    ...(submenus.length > 0 ? [separator()] : []),
    command('app.settings', { label: t('Plugins verwalten…') }, commands),
  ];
}

/* ── Nyu ───────────────────────────────────────────────── */

function nyuMenu(): MenuEntry[] {
  const commands = allCommands();
  const settings = getSettings();
  const c = (id: string, options: { label?: string; checked?: boolean } = {}) =>
    command(id, options, commands);
  const pomodoro = getPomodoro();
  return [
    c('nyu.open', { label: t('Nyu-Zentrale öffnen…') }),
    c('nyu.achievements', { label: t('Erfolge…') }),
    c('nyu.wardrobe', { label: t('Garderobe…') }),
    separator(),
    pomodoro.phase === null
      ? c('pomodoro.start', { label: t('Pomodoro starten') })
      : c('pomodoro.stop', { label: t('Pomodoro beenden') }),
    c('pomodoro.pause', {
      label:
        pomodoro.phase !== null && pomodoro.endsAt === null
          ? t('Pomodoro fortsetzen')
          : t('Pomodoro pausieren'),
    }),
    c('pomodoro.skip', { label: t('Abschnitt überspringen') }),
    separator(),
    c('nyu.pet'),
    c('nyu.dance'),
    separator(),
    ...NYU_MODES.map(({ id, mode }) => c(id, { checked: settings.nyuMode === mode })),
    separator(),
    ...NYU_SWITCHES.map(({ id, key }) => c(id, { checked: settings[key] })),
  ];
}

/* ── The row ───────────────────────────────────────────── */

export const MENUS: readonly TopMenu[] = [
  { id: 'file', label: () => t(N_('Datei')), items: fileMenu },
  { id: 'search', label: () => t(N_('Suchen')), items: searchMenu },
  { id: 'view', label: () => t(N_('Ansicht')), items: viewMenu },
  { id: 'encoding', label: () => t(N_('Codierung')), items: encodingMenu },
  { id: 'language', label: () => t(N_('Sprache')), items: languageMenu },
  { id: 'settings', label: () => t(N_('Einstellungen')), items: settingsMenu },
  { id: 'tools', label: () => t(N_('Werkzeuge')), items: toolsMenu },
  { id: 'plugins', label: () => t(N_('Plugins')), items: pluginsMenu },
  { id: 'nyu', label: () => t(N_('Nyu')), items: nyuMenu },
];
