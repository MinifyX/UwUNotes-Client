/**
 * Plugins → Befehl ausführen, Notepad++'s NppExec without the scripting: a
 * shell command with the current file filled in, run in its folder, the output
 * in a panel at the bottom of the window.
 *
 * Off by default, because it runs whatever is typed into it. The dialog and the
 * panel are app components behind the dialog slot and `lib/run-command.ts`;
 * this module only registers the plugin. Every saved command is a command of
 * its own, so it shows up in this plugin's submenu and in the palette — the
 * plugin registers itself again whenever the list changes.
 */

import { openDialog } from '../../lib/commands';
import { N_, t } from '../../lib/i18n';
import { runCommand } from '../../lib/run-command';
import { savedCommands, subscribeSaved } from '../../lib/saved-commands';
import { registerPlugin } from './registry';

function register(): void {
  registerPlugin({
    id: 'run-command',
    name: N_('Befehl ausführen'),
    description: N_(
      'Führt Shell-Befehle für die aktuelle Datei aus und zeigt die Ausgabe unten im Fenster. Gespeicherte Befehle stehen im Plugins-Menü.',
    ),
    defaultEnabled: false,
    commands: [
      {
        id: 'run-command.open',
        title: () => t('Befehl ausführen…'),
        run: () => openDialog('runCommand'),
      },
      ...savedCommands().map((entry) => ({
        id: `run-command.saved.${entry.id}`,
        // The user's own name for it: not translated.
        title: () => entry.name,
        run: () => runCommand(entry),
      })),
    ],
  });
}

export function registerRunCommand(): void {
  register();
  subscribeSaved(register);
}
