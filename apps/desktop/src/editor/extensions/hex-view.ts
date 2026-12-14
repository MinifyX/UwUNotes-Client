/**
 * Hex-Ansicht as a plugin: one command that opens the app's hex dialog.
 *
 * The dialog itself is app UI (`components/HexDialog.tsx`, `lib/hex-view.ts`),
 * because it reads the disk and draws its own grid — two things a plugin does
 * not do. What the plugin owns is the switch: off, the command, the Plugins
 * submenu and the "Hex-Ansicht" offer for binary and oversized files all go.
 */

import { N_, t } from '../../lib/i18n';
import { openHexView } from '../../lib/hex-view';
import { pluginEnabled, registerPlugin } from './registry';

const ID = 'hex-view';

export function hexViewEnabled(): boolean {
  return pluginEnabled(ID);
}

export function registerHexView(): void {
  registerPlugin({
    id: ID,
    name: N_('Hex-Ansicht'),
    description: N_(
      'Zeigt die Bytes der Datei als Hex und ASCII, auch für Binärdateien und Dateien, die für den Editor zu groß sind.',
    ),
    defaultEnabled: true,
    commands: [
      { id: 'hex-view.open', title: () => t('Hex-Ansicht öffnen'), run: () => openHexView() },
    ],
  });
}
