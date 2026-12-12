/**
 * Everything the app can do, as one list.
 *
 * The command palette, the keyboard and any menu that ever gets built all run
 * the same entries, so a thing that works from one works from all three and the
 * "what is this bound to?" answer is written down once. Ids are stable strings
 * because `lib/shortcuts.ts` refers to them and a session file might one day
 * too; titles are functions because they are translated and the language can
 * change while the palette is open.
 *
 * Commands that open something — the palette itself, find, settings, about —
 * flip {@link openDialog} rather than calling into a component. The dialogs are
 * written by other agents and import *from* here; if this module imported them
 * back, the import graph would be a circle and the palette would be undefined
 * exactly when it is needed.
 */

import { useSyncExternalStore } from 'react';
import { redo, undo } from '@codemirror/commands';
import type { Eol } from './api';
import { ENCODINGS, EOLS, eolName } from './encodings';
import { allDocs, getMeta, patchMeta } from './documents';
import {
  closeDocSafely,
  hasClosedTabs,
  newFile,
  openFileDialog,
  openFolderDialog,
  reopenClosedTab,
  renameDoc,
  reopenWithEncoding,
  saveAll,
  saveCopyAs,
  saveDoc,
  setDocEncoding,
  setDocEol,
} from './files';
import { N_, t } from './i18n';
import { setNyuTab, type NyuTab } from './nyu-page';
import { MAX_PANES, nextPane, paneCount } from './layout';
import {
  hasLastRecording,
  isRecording,
  macroLabel,
  playLast,
  playMacro,
  playUntilEndOfFile,
  recordCommand,
  savedMacros,
  startRecording,
  stopRecording,
} from './macros';
import { dance, petCompanion } from './nyu';
import { getPomodoro, skipPhase, startFocus, stopFocus, togglePomodoro } from './nyu-pomodoro';
import { ask } from './prompt';
import { getSettings, nyuLocked, updateSettings } from './settings';
import { macroShortcutText, shortcutLabel } from './shortcuts';
import { toast } from './toast';
import { activeView, focusActiveView } from './views';
import { bookmarkCommands } from './bookmarks';
import { setSidebarView, toggleSidebar } from './chrome';
import { emptyTrashAsked, trashEntries } from './notebook';
import { getCompare, gotoDifference, setSyncScroll, toggleCompare } from './compare';
import { HASH_ALGORITHMS, hashSelectionToClipboard, requestHash } from './hash-tool';
import { markdownCommands } from './preview';
import { historyCommands } from './history';
import { printDoc } from './print';
import { canCloseInPane, closeAllUnpinned, closeInPane, togglePinned } from './tab-actions';
import { toggleZen, zenActive } from './zen';
import { getZoom, resetZoom, stepZoom, ZOOM_DEFAULT, ZOOM_MAX, ZOOM_MIN } from './zoom';
import {
  activeDocId,
  arrangeColumns,
  canSplit,
  closePane,
  cyclePane,
  cycleTab,
  getWorkspace,
  moveTabToPane,
  splitActivePane,
  tabsIn,
} from './workspace';
import { checkForUpdateNow, updatesAvailableInApp } from './updates';
import { pluginCommands } from '../editor/extensions/registry';
import { applyDocLanguage } from '../editor/setup';
import { LANGUAGES } from '../editor/languages';
import { getFind } from './find';
import { requestLarge } from './large-files';
import { findAllFromBar } from './project-search';

export type Command = {
  id: string;
  title: () => string;
  group: () => string;
  shortcut?: string;
  enabled?: () => boolean;
  run: () => void | Promise<void>;
};

/* ── The one bit of UI state that lives here ───────────── */

/**
 * Which overlay is open, if any.
 *
 * Exactly one at a time: a find bar behind a settings page behind a palette is
 * three Escape presses and no idea which one is listening.
 */
export type DialogName =
  | 'palette'
  | 'find'
  | 'replace'
  | 'projectSearch'
  | 'gotoLine'
  | 'macros'
  | 'settings'
  | 'about'
  | 'hash'
  | 'runCommand'
  | 'hex'
  | 'multiReplace'
  | 'nyu';

export type UiState = { readonly dialog: DialogName | null };

let ui: UiState = { dialog: null };
const uiListeners = new Set<() => void>();

function commitUi(next: UiState) {
  ui = next;
  for (const listener of uiListeners) listener();
}

function subscribeUi(listener: () => void): () => void {
  uiListeners.add(listener);
  return () => uiListeners.delete(listener);
}

export function getUiState(): UiState {
  return ui;
}

export function useUiState(): UiState {
  return useSyncExternalStore(subscribeUi, getUiState);
}

export function openDialog(name: DialogName): void {
  // A large file has its own search and line field; the editor's find bar
  // would search the empty stand-in behind it.
  if (name === 'find' || name === 'replace' || name === 'gotoLine') {
    const active = activeDocId();
    if (active && getMeta(active)?.large) {
      requestLarge(name === 'gotoLine' ? 'gotoLine' : 'find');
      return;
    }
  }
  if (ui.dialog !== name) commitUi({ dialog: name });
}

export function closeDialog(): void {
  if (ui.dialog === null) return;
  commitUi({ dialog: null });
  // Whatever was open had the keyboard. Without this the next keystroke goes
  // into the void instead of into the file.
  focusActiveView();
}

export function toggleDialog(name: DialogName): void {
  if (ui.dialog === name) closeDialog();
  else openDialog(name);
}

/* ── Running ───────────────────────────────────────────── */

export function allCommands(): Command[] {
  return [
    ...fileCommands(),
    ...editCommands(),
    ...searchCommands(),
    ...viewCommands(),
    ...markdownCommands(),
    ...bookmarkCommands(),
    ...encodingCommands(),
    ...eolCommands(),
    ...languageCommands(),
    ...macroCommands(),
    ...notebookCommands(),
    ...toolCommands(),
    ...historyCommands(),
    ...extensionCommands(),
    ...nyuCommands(),
    ...appCommands(),
  ];
}

/**
 * Whether a command exists and may run right now. For the keyboard, which
 * must leave a key to the browser when the command it stands for would do
 * nothing — see `markdown.togglePreview` in `lib/shortcuts.ts`.
 */
export function commandEnabled(id: string): boolean {
  const command = allCommands().find((entry) => entry.id === id);
  return command !== undefined && (!command.enabled || command.enabled());
}

export function runCommand(id: string): void {
  const command = allCommands().find((entry) => entry.id === id);
  if (!command) return;
  // A disabled command reached by shortcut is a no-op, not an error: Ctrl+W
  // with nothing open should do nothing quietly.
  if (command.enabled && !command.enabled()) return;

  const dialogBefore = ui.dialog;
  void Promise.resolve(command.run()).catch((error: unknown) => {
    toast('error', t('Befehl fehlgeschlagen: {message}', { message: String(error) }));
  });

  // While a macro is being recorded, a command the user runs belongs in it —
  // with two exceptions. A command that opened or closed an overlay was the
  // user looking for the next command, not the macro doing anything, and a
  // replay that stops to open the palette is not a replay. And the macro
  // commands themselves: "stop recording" is how a recording ends, not
  // something a recording should contain.
  if (isRecording() && ui.dialog === dialogBefore && !id.startsWith('macro.')) {
    recordCommand(id);
  }
}

/**
 * Commands matching `query`, best first.
 *
 * A subsequence match rather than a substring one, so `spa` finds "Speichern
 * als…" — which is how everyone types into a palette once they trust it. The
 * score is the number of characters skipped, so a tight early match wins.
 */
export function matchCommands(query: string): Command[] {
  const available = allCommands().filter((command) => !command.enabled || command.enabled());
  const needle = query.trim().toLowerCase();
  if (!needle) return available;

  const scored: { command: Command; score: number }[] = [];
  for (const command of available) {
    const score = scoreMatch(`${command.group()} ${command.title()}`.toLowerCase(), needle);
    if (score !== null) scored.push({ command, score });
  }
  scored.sort((a, b) => a.score - b.score);
  return scored.map((entry) => entry.command);
}

function scoreMatch(haystack: string, needle: string): number | null {
  let from = 0;
  let previous = -1;
  let score = 0;
  for (const character of needle) {
    if (character === ' ') continue;
    const at = haystack.indexOf(character, from);
    if (at < 0) return null;
    // Gaps cost, and a first hit deep in the string costs its whole offset.
    score += previous < 0 ? at : at - previous - 1;
    previous = at;
    from = at + 1;
  }
  return score;
}

/* ── The list ──────────────────────────────────────────── */

function fileCommands(): Command[] {
  const group = () => t('Datei');
  const hasDoc = () => activeDocId() !== null;
  return [
    {
      id: 'file.new',
      title: () => t('Neue Datei'),
      group,
      shortcut: shortcutLabel('file.new'),
      run: newFile,
    },
    {
      id: 'file.open',
      title: () => t('Datei öffnen…'),
      group,
      shortcut: shortcutLabel('file.open'),
      run: openFileDialog,
    },
    {
      id: 'file.openFolder',
      title: () => t('Ordner öffnen…'),
      group,
      shortcut: shortcutLabel('file.openFolder'),
      run: openFolderDialog,
    },
    {
      id: 'file.save',
      title: () => t('Speichern'),
      group,
      shortcut: shortcutLabel('file.save'),
      enabled: hasDoc,
      run: async () => {
        const id = activeDocId();
        if (id) await saveDoc(id);
      },
    },
    {
      id: 'file.saveAs',
      title: () => t('Speichern unter…'),
      group,
      shortcut: shortcutLabel('file.saveAs'),
      enabled: hasDoc,
      run: async () => {
        const id = activeDocId();
        if (id) await saveDoc(id, true);
      },
    },
    {
      id: 'file.saveCopyAs',
      title: () => t('Kopie speichern unter…'),
      group,
      enabled: hasDoc,
      run: async () => {
        const id = activeDocId();
        if (id) await saveCopyAs(id);
      },
    },
    {
      id: 'file.saveAll',
      title: () => t('Alles speichern'),
      group,
      enabled: () => allDocs().some((doc) => doc.meta.dirty),
      run: saveAll,
    },
    {
      id: 'file.rename',
      title: () => t('Umbenennen…'),
      group,
      enabled: hasDoc,
      run: async () => {
        const id = activeDocId();
        if (id) await renameDoc(id);
      },
    },
    {
      id: 'file.print',
      title: () => t('Drucken…'),
      group,
      shortcut: shortcutLabel('file.print'),
      enabled: hasDoc,
      run: async () => {
        const id = activeDocId();
        if (id) await printDoc(id);
      },
    },
    {
      id: 'file.close',
      title: () => t('Tab schließen'),
      group,
      shortcut: shortcutLabel('file.close'),
      enabled: hasDoc,
      run: async () => {
        const id = activeDocId();
        if (id) await closeDocSafely(id);
      },
    },
    {
      id: 'file.closeAll',
      title: () => t('Alle Tabs schließen'),
      group,
      shortcut: shortcutLabel('file.closeAll'),
      enabled: hasDoc,
      // Pinned tabs stay, as they do for every bulk close; see `lib/tabs.ts`.
      // Quitting closes no tab at all: the window's close guard in `App.tsx`
      // writes the session and the drafts, and the next start brings back
      // every tab, pinned or not.
      run: async () => {
        await closeAllUnpinned();
      },
    },
    {
      id: 'file.closeOthers',
      title: () => t('Andere Tabs schließen'),
      group,
      enabled: () => canCloseInPane(getWorkspace().activePane, activeDocId(), 'others'),
      run: async () => {
        await closeInPane(getWorkspace().activePane, activeDocId(), 'others');
      },
    },
    {
      id: 'file.closeToRight',
      title: () => t('Tabs rechts schließen'),
      group,
      enabled: () => canCloseInPane(getWorkspace().activePane, activeDocId(), 'right'),
      run: async () => {
        await closeInPane(getWorkspace().activePane, activeDocId(), 'right');
      },
    },
    {
      id: 'file.reopenClosed',
      title: () => t('Geschlossenen Tab wiederherstellen'),
      group,
      shortcut: shortcutLabel('file.reopenClosed'),
      enabled: hasClosedTabs,
      run: reopenClosedTab,
    },
  ];
}

function editCommands(): Command[] {
  const group = () => t('Bearbeiten');
  const hasView = () => activeView() !== undefined;
  return [
    {
      id: 'edit.undo',
      title: () => t('Rückgängig'),
      group,
      enabled: hasView,
      run: () => {
        const view = activeView();
        if (view) undo(view);
      },
    },
    {
      id: 'edit.redo',
      title: () => t('Wiederholen'),
      group,
      enabled: hasView,
      run: () => {
        const view = activeView();
        if (view) redo(view);
      },
    },
  ];
}

function searchCommands(): Command[] {
  const group = () => t('Suchen');
  const hasDoc = () => activeDocId() !== null;
  return [
    {
      id: 'find.find',
      title: () => t('Suchen'),
      group,
      shortcut: shortcutLabel('find.find'),
      enabled: hasDoc,
      run: () => openDialog('find'),
    },
    {
      id: 'find.replace',
      title: () => t('Ersetzen'),
      group,
      shortcut: shortcutLabel('find.replace'),
      enabled: hasDoc,
      run: () => openDialog('replace'),
    },
    {
      id: 'find.inFiles',
      title: () => t('In Dateien suchen'),
      group,
      shortcut: shortcutLabel('find.inFiles'),
      run: () => openDialog('projectSearch'),
    },
    {
      id: 'find.allInDoc',
      title: () => t('Alle in aktueller Datei finden'),
      group,
      enabled: () => hasDoc() && getFind().query.length > 0,
      run: () => findAllFromBar('current'),
    },
    {
      id: 'find.allInOpen',
      title: () => t('Alle in offenen Dateien finden'),
      group,
      enabled: () => getFind().query.length > 0,
      run: () => findAllFromBar('open'),
    },
    {
      id: 'find.gotoLine',
      title: () => t('Gehe zu Zeile…'),
      group,
      shortcut: shortcutLabel('find.gotoLine'),
      enabled: hasDoc,
      run: () => openDialog('gotoLine'),
    },
  ];
}

function viewCommands(): Command[] {
  const group = () => t('Ansicht');
  const split = () => paneCount(getWorkspace().layout) > 1;
  const manyTabs = () => tabsIn(getWorkspace().activePane).length > 1;
  return [
    {
      id: 'tab.next',
      title: () => t('Nächster Tab'),
      group,
      shortcut: shortcutLabel('tab.next'),
      enabled: manyTabs,
      run: () => cycleTab(),
    },
    {
      id: 'tab.previous',
      title: () => t('Vorheriger Tab'),
      group,
      shortcut: shortcutLabel('tab.previous'),
      enabled: manyTabs,
      run: () => cycleTab(true),
    },
    {
      id: 'tab.togglePin',
      title: () => {
        const id = activeDocId();
        return id && getMeta(id)?.pinned ? t('Tab lösen') : t('Tab anheften');
      },
      group,
      enabled: () => activeDocId() !== null,
      run: () => {
        const id = activeDocId();
        if (id) togglePinned(id);
      },
    },
    {
      id: 'view.zen',
      title: () => (zenActive() ? t('Zen-Modus beenden') : t('Zen-Modus')),
      group,
      shortcut: shortcutLabel('view.zen'),
      run: toggleZen,
    },
    {
      id: 'view.toggleTypewriter',
      title: () => t('Schreibmaschinen-Scrollen umschalten'),
      group,
      run: () => updateSettings({ typewriterScrolling: !getSettings().typewriterScrolling }),
    },
    {
      id: 'view.toggleZenFocusDim',
      title: () => t('Fokus-Abdunklung im Zen-Modus umschalten'),
      group,
      run: () => updateSettings({ zenFocusDim: !getSettings().zenFocusDim }),
    },
    {
      id: 'view.splitRight',
      title: () => t('Nach rechts teilen'),
      group,
      shortcut: shortcutLabel('view.splitRight'),
      enabled: canSplit,
      run: () => void splitActivePane('horizontal'),
    },
    {
      id: 'view.splitDown',
      title: () => t('Nach unten teilen'),
      group,
      shortcut: shortcutLabel('view.splitDown'),
      enabled: canSplit,
      run: () => void splitActivePane('vertical'),
    },
    {
      id: 'view.columns1',
      title: () => t('Ein Bereich'),
      group,
      enabled: split,
      run: () => arrangeColumns(1),
    },
    {
      id: 'view.columns2',
      title: () => t('Zwei Tabs nebeneinander'),
      group,
      shortcut: shortcutLabel('view.columns2'),
      run: () => arrangeColumns(2),
    },
    {
      id: 'view.columns3',
      title: () => t('Drei Tabs nebeneinander'),
      group,
      shortcut: shortcutLabel('view.columns3'),
      run: () => arrangeColumns(MAX_PANES),
    },
    {
      id: 'view.compare',
      title: () => (getCompare().active ? t('Vergleich beenden') : t('Zwei Dateien vergleichen')),
      group,
      shortcut: shortcutLabel('view.compare'),
      run: toggleCompare,
    },
    {
      id: 'view.compareSyncScroll',
      title: () => t('Synchron scrollen'),
      group,
      enabled: () => getCompare().active,
      run: () => setSyncScroll(!getCompare().syncScroll),
    },
    {
      id: 'view.nextDifference',
      title: () => t('Nächster Unterschied'),
      group,
      shortcut: shortcutLabel('view.nextDifference'),
      enabled: () => (getCompare().differences ?? 0) > 0,
      run: () => gotoDifference(),
    },
    {
      id: 'view.previousDifference',
      title: () => t('Vorheriger Unterschied'),
      group,
      shortcut: shortcutLabel('view.previousDifference'),
      enabled: () => (getCompare().differences ?? 0) > 0,
      run: () => gotoDifference(true),
    },
    {
      id: 'view.showOutline',
      title: () => t('Gliederung zeigen'),
      group,
      run: () => setSidebarView('outline'),
    },
    {
      id: 'view.toggleSidebar',
      title: () => t('Seitenleiste'),
      group,
      shortcut: shortcutLabel('view.toggleSidebar'),
      run: toggleSidebar,
    },
    {
      id: 'view.closePane',
      title: () => t('Bereich schließen'),
      group,
      shortcut: shortcutLabel('view.closePane'),
      enabled: split,
      run: () => closePane(getWorkspace().activePane),
    },
    {
      id: 'view.nextPane',
      title: () => t('Nächster Bereich'),
      group,
      shortcut: shortcutLabel('view.nextPane'),
      enabled: split,
      run: () => cyclePane(),
    },
    {
      id: 'view.moveTabToOtherPane',
      title: () => t('Tab in den anderen Bereich verschieben'),
      group,
      shortcut: shortcutLabel('view.moveTabToOtherPane'),
      enabled: () => split() && activeDocId() !== null,
      run: () => {
        const doc = activeDocId();
        const workspace = getWorkspace();
        const target = nextPane(workspace.layout, workspace.activePane);
        if (doc && target !== workspace.activePane) moveTabToPane(doc, target);
      },
    },
    {
      id: 'view.toggleWrap',
      title: () => t('Zeilenumbruch umschalten'),
      group,
      run: () => updateSettings({ wrap: getSettings().wrap === 'off' ? 'window' : 'off' }),
    },
    {
      id: 'view.toggleMinimap',
      title: () => t('Minimap umschalten'),
      group,
      run: () => updateSettings({ minimap: !getSettings().minimap }),
    },
    {
      id: 'view.toggleLineNumbers',
      title: () => t('Zeilennummern umschalten'),
      group,
      run: () => updateSettings({ lineNumbers: !getSettings().lineNumbers }),
    },
    {
      id: 'view.toggleWhitespace',
      title: () => t('Leerzeichen anzeigen'),
      group,
      run: () => updateSettings({ showWhitespace: !getSettings().showWhitespace }),
    },
    // The zoom is a view of the text, not the font size setting: see
    // `lib/zoom.ts`. Ctrl+wheel does the same, in finer steps.
    {
      id: 'view.zoomIn',
      title: () => t('Vergrößern'),
      group,
      shortcut: shortcutLabel('view.zoomIn'),
      enabled: () => getZoom() < ZOOM_MAX,
      run: () => stepZoom(1),
    },
    {
      id: 'view.zoomOut',
      title: () => t('Verkleinern'),
      group,
      shortcut: shortcutLabel('view.zoomOut'),
      enabled: () => getZoom() > ZOOM_MIN,
      run: () => stepZoom(-1),
    },
    {
      id: 'view.zoomReset',
      title: () => t('Zoom zurücksetzen (100 %)'),
      group,
      shortcut: shortcutLabel('view.zoomReset'),
      enabled: () => getZoom() !== ZOOM_DEFAULT,
      run: resetZoom,
    },
  ];
}

/**
 * Two commands per encoding, because they are genuinely two different wishes:
 * "this file was decoded wrong, read it again" and "write this file as
 * something else next time".
 */
function encodingCommands(): Command[] {
  const group = () => t('Bearbeiten');
  const commands: Command[] = [];
  for (const entry of ENCODINGS) {
    commands.push({
      id: `encoding.write.${entry.label}`,
      title: () => t('Speichern als {encoding}', { encoding: entry.name }),
      group,
      enabled: () => activeDocId() !== null,
      run: () => {
        const id = activeDocId();
        if (id) setDocEncoding(id, entry.label);
      },
    });
    commands.push({
      id: `encoding.reopen.${entry.label}`,
      title: () => t('Neu öffnen mit {encoding}', { encoding: entry.name }),
      group,
      // Only a file on disk can be read a second time.
      enabled: () => {
        const id = activeDocId();
        return id !== null && Boolean(getMeta(id)?.path);
      },
      run: async () => {
        const id = activeDocId();
        if (id) await reopenWithEncoding(id, entry.label);
      },
    });
  }
  commands.push({
    id: 'encoding.toggleBom',
    title: () => t('Byte-Order-Mark umschalten'),
    group,
    enabled: () => activeDocId() !== null,
    run: () => {
      const id = activeDocId();
      const meta = id ? getMeta(id) : undefined;
      if (id && meta) patchMeta(id, { bom: !meta.bom });
    },
  });
  return commands;
}

function eolCommands(): Command[] {
  const group = () => t('Bearbeiten');
  return EOLS.map((eol: Eol) => ({
    id: `eol.${eol}`,
    title: () => t('Zeilenenden: {eol}', { eol: eolName(eol) }),
    group,
    enabled: () => activeDocId() !== null,
    run: () => {
      const id = activeDocId();
      if (id) setDocEol(id, eol);
    },
  }));
}

function languageCommands(): Command[] {
  const group = () => t('Sprache');
  const hasDoc = () => activeDocId() !== null;

  const setLanguage = async (languageId: string | null) => {
    const id = activeDocId();
    if (!id) return;
    patchMeta(id, { languageOverride: languageId });
    await applyDocLanguage(id);
  };

  const commands: Command[] = [
    {
      id: 'language.auto',
      title: () => t('Sprache: automatisch erkennen'),
      group,
      enabled: hasDoc,
      run: () => setLanguage(null),
    },
  ];
  for (const language of LANGUAGES) {
    commands.push({
      id: `language.${language.id}`,
      title: () => t('Sprache: {name}', { name: language.name }),
      group,
      enabled: hasDoc,
      run: () => setLanguage(language.id),
    });
  }
  return commands;
}

/**
 * Recording, playback, and one entry per saved macro.
 *
 * The saved ones are here rather than only in the manager because the palette
 * is how anybody with more than three macros finds the right one — by typing
 * its name, which is the whole reason a macro has a name.
 */
function macroCommands(): Command[] {
  const group = () => t('Makro');

  const commands: Command[] = [
    {
      id: 'macro.toggleRecording',
      // One command, two titles: a separate "stop" entry would sit in the
      // palette doing nothing for the ninety-nine per cent of the time when
      // nothing is being recorded.
      title: () => (isRecording() ? t('Aufzeichnung beenden') : t('Makro aufzeichnen')),
      group,
      shortcut: shortcutLabel('macro.toggleRecording'),
      enabled: () => isRecording() || activeView() !== undefined,
      run: () => (isRecording() ? stopRecording() : startRecording()),
    },
    {
      id: 'macro.playLast',
      title: () => t('Letzte Aufzeichnung abspielen'),
      group,
      shortcut: shortcutLabel('macro.playLast'),
      enabled: hasLastRecording,
      run: () => playLast(),
    },
    {
      id: 'macro.playLastTimes',
      title: () => t('Letzte Aufzeichnung mehrfach abspielen…'),
      group,
      enabled: hasLastRecording,
      run: async () => {
        // `ask()` offers buttons and no field, so this offers the counts people
        // actually reach for. The manager has the number box for the rest.
        const choice = await ask(t('Wie oft abspielen?'), undefined, [
          { id: '2', label: '2×' },
          { id: '5', label: '5×' },
          { id: '10', label: '10×' },
          { id: '50', label: '50×' },
          { id: 'cancel', label: t('Abbrechen'), tone: 'quiet' },
        ]);
        const times = Number(choice);
        if (Number.isFinite(times) && times > 0) await playLast(times);
      },
    },
    {
      id: 'macro.playToEnd',
      title: () => t('Aufzeichnung bis zum Dateiende abspielen'),
      group,
      enabled: hasLastRecording,
      run: () => playUntilEndOfFile(),
    },
    {
      id: 'macro.saveRecording',
      title: () => t('Aufzeichnung unter einem Namen speichern…'),
      group,
      enabled: hasLastRecording,
      // The name field lives in the manager. A command that opens the place
      // where the thing happens beats a second dialog that does the same job.
      run: () => openDialog('macros'),
    },
    {
      id: 'macro.manage',
      title: () => t('Makros verwalten…'),
      group,
      run: () => openDialog('macros'),
    },
  ];

  for (const macro of savedMacros()) {
    commands.push({
      id: `macro.play.${macro.id}`,
      title: () => t('Makro abspielen: {name}', { name: macroLabel(macro) }),
      group,
      shortcut: macro.shortcut ? macroShortcutText(macro.shortcut) : undefined,
      run: () => playMacro(macro.id),
    });
  }
  return commands;
}

/**
 * Tools → Hash: per algorithm, the dialog for text, the dialog for files, and
 * the selection straight into the clipboard — Notepad++'s three MD5 entries,
 * for every algorithm rather than just the one.
 */
/** The notebook view and its trash; see `lib/notebook.ts`. */
function notebookCommands(): Command[] {
  const group = () => t('Notizbuch');
  return [
    {
      id: 'notes.show',
      title: () => t('Notizbuch zeigen'),
      group,
      run: () => setSidebarView('notebook'),
    },
    {
      id: 'notes.showTrash',
      title: () => t('Papierkorb anzeigen'),
      group,
      run: () => setSidebarView('trash'),
    },
    {
      id: 'notes.emptyTrash',
      title: () => t('Papierkorb leeren'),
      group,
      enabled: () => trashEntries().length > 0,
      run: emptyTrashAsked,
    },
  ];
}

function toolCommands(): Command[] {
  const group = () => t('Werkzeuge');
  const commands: Command[] = [
    {
      id: 'tools.hash',
      title: () => t('Prüfsumme erzeugen…'),
      group,
      run: () => {
        requestHash('sha256', 'text');
        openDialog('hash');
      },
    },
  ];
  for (const algorithm of HASH_ALGORITHMS) {
    commands.push(
      {
        id: `tools.hash.${algorithm.id}.text`,
        title: () => t('{algorithm} erzeugen…', { algorithm: algorithm.name }),
        group,
        run: () => {
          requestHash(algorithm.id, 'text');
          openDialog('hash');
        },
      },
      {
        id: `tools.hash.${algorithm.id}.files`,
        title: () => t('{algorithm} von Dateien erzeugen…', { algorithm: algorithm.name }),
        group,
        run: () => {
          requestHash(algorithm.id, 'files');
          openDialog('hash');
        },
      },
      {
        id: `tools.hash.${algorithm.id}.selection`,
        title: () =>
          t('{algorithm} der Auswahl in die Zwischenablage', { algorithm: algorithm.name }),
        group,
        enabled: () => activeView() !== undefined,
        run: () => hashSelectionToClipboard(algorithm.id),
      },
    );
  }
  return commands;
}

/**
 * What the enabled editor plugins contribute.
 *
 * A plugin may be nothing but commands, and a plugin that is switched off
 * contributes none — `pluginCommands()` has already done that filtering, which
 * is why there is no `enabled` here to second-guess it.
 */
function extensionCommands(): Command[] {
  const group = () => t('Erweiterungen');
  return pluginCommands().map((command) => ({
    id: command.id,
    title: command.title,
    group,
    run: command.run,
  }));
}

/** The page lands on a tab; `lib/nyu-page.ts` remembers which. */
function openNyuPage(tab: NyuTab): void {
  setNyuTab(tab);
  openDialog('nyu');
}

/** How much Nyu does, as three commands so the Nyu menu can tick one. */
export const NYU_MODES = [
  {
    id: 'nyu.modeNormal',
    mode: 'normal',
    title: N_('Nyu: normal'),
    label: N_('Normal'),
    hint: N_(
      'Nyu reagiert auf vieles, gibt Tipps und meldet Erfolge. Die Schalter darunter regeln die Einzelheiten.',
    ),
  },
  {
    id: 'nyu.modeQuiet',
    mode: 'quiet',
    title: N_('Nyu: ruhig'),
    label: N_('Ruhig'),
    hint: N_(
      'Nyu zeigt sich nur in ruhigen Momenten: leerer Tab, Speichern, lange Suche. Keine Tipps, keine Meldungen, keine Gastauftritte.',
    ),
  },
  {
    id: 'nyu.modeOff',
    mode: 'off',
    title: N_('Nyu: aus'),
    label: N_('Aus'),
    hint: N_('Kein Nyu, nirgends.'),
  },
] as const;

/**
 * Nyu's on/off settings as commands, so the Nyu menu can tick them and the
 * palette can flip them. Settings → Nyu and the Nyu-Zentrale show the same
 * switches; all three write the same keys.
 */
export const NYU_SWITCHES = [
  { id: 'nyu.toggleCompanion', key: 'nyuCompanion', title: N_('Nyu in der Statusleiste') },
  { id: 'nyu.toggleGimmicks', key: 'nyuGimmicks', title: N_('Spielereien') },
  { id: 'nyu.toggleOccasions', key: 'nyuOccasions', title: N_('Anlässe') },
  { id: 'nyu.toggleLevels', key: 'nyuLevels', title: N_('Level und Erfolge') },
  { id: 'nyu.toggleTips', key: 'nyuTips', title: N_('Tipps') },
  {
    id: 'nyu.togglePomodoroButton',
    key: 'pomodoroButton',
    title: N_('Pomodoro-Knopf in der Statusleiste'),
  },
] as const;

/**
 * Nyu's corner of the palette: the Pomodoro, her achievements, and two
 * commands that exist purely to make her do something.
 */
function nyuCommands(): Command[] {
  const group = () => t('Nyu');
  const pomodoro = getPomodoro();
  return [
    {
      id: 'nyu.open',
      title: () => t('Nyu-Zentrale öffnen'),
      group,
      run: () => openNyuPage('overview'),
    },
    {
      id: 'nyu.achievements',
      title: () => t('Nyu-Erfolge'),
      group,
      run: () => openNyuPage('achievements'),
    },
    {
      id: 'nyu.wardrobe',
      title: () => t('Nyus Garderobe'),
      group,
      run: () => openNyuPage('wardrobe'),
    },
    ...NYU_MODES.map(({ id, mode, title }): Command => ({
      id,
      title: () => t(title),
      group,
      run: () => updateSettings({ nyuMode: mode }),
    })),
    ...NYU_SWITCHES.map(({ id, key, title }): Command => ({
      id,
      title: () => t(title),
      group,
      enabled: () => {
        const settings = getSettings();
        if (key === 'pomodoroButton') return true;
        // Tips come out of the companion's mouth; without her there is nobody to say them.
        if (key === 'nyuTips' && !settings.nyuCompanion) return false;
        return !nyuLocked(settings, key);
      },
      run: () => updateSettings({ [key]: !getSettings()[key] }),
    })),
    {
      id: 'nyu.pet',
      title: () => t('Nyu streicheln'),
      group,
      run: petCompanion,
    },
    {
      id: 'nyu.dance',
      title: () => t('Nyu tanzen lassen'),
      group,
      run: dance,
    },
    {
      id: 'pomodoro.start',
      title: () => t('Nyu-Pomodoro starten'),
      group,
      enabled: () => getPomodoro().phase === null,
      run: () => startFocus(),
    },
    {
      id: 'pomodoro.pause',
      title: () =>
        pomodoro.phase !== null && pomodoro.endsAt === null
          ? t('Nyu-Pomodoro fortsetzen')
          : t('Nyu-Pomodoro pausieren'),
      group,
      enabled: () => getPomodoro().phase !== null,
      run: () => togglePomodoro(),
    },
    {
      id: 'pomodoro.skip',
      title: () => t('Nyu-Pomodoro: Abschnitt überspringen'),
      group,
      enabled: () => getPomodoro().phase !== null,
      run: () => skipPhase(),
    },
    {
      id: 'pomodoro.stop',
      title: () => t('Nyu-Pomodoro beenden'),
      group,
      enabled: () => getPomodoro().phase !== null,
      run: () => stopFocus(),
    },
  ];
}

function appCommands(): Command[] {
  const group = () => t('Einstellungen');
  return [
    {
      id: 'app.palette',
      title: () => t('Befehlspalette'),
      group,
      shortcut: shortcutLabel('app.palette'),
      run: () => toggleDialog('palette'),
    },
    {
      id: 'app.settings',
      title: () => t('Einstellungen'),
      group,
      shortcut: shortcutLabel('app.settings'),
      run: () => openDialog('settings'),
    },
    {
      id: 'app.importNpp',
      title: () => t('Aus Notepad++ übernehmen'),
      group,
      run: () => import('./npp-import').then((module) => module.importFromNotepadPlusPlus()),
    },
    {
      id: 'app.about',
      title: () => t('Über UwUNotes'),
      group,
      run: () => openDialog('about'),
    },
    // Not there at all where the store does the updating, rather than greyed:
    // a disabled "check for updates" reads as a broken one.
    ...(updatesAvailableInApp()
      ? [
          {
            id: 'app.checkUpdates',
            title: () => t('Nach Updates suchen'),
            group,
            run: () => checkForUpdateNow(),
          },
        ]
      : []),
  ];
}
