/**
 * Mehrfach-Ersetzen, like Notepad++'s MultiReplace: a list of find → replace
 * rows applied at once. The logic is `lib/multi-replace.ts`; a list of rows
 * needs a form, so the command opens the app's own dialog
 * (`components/MultiReplaceDialog.tsx`) through the dialog slot.
 */

import { openDialog } from '../../lib/commands';
import { N_, t } from '../../lib/i18n';
import { registerPlugin } from './registry';

export function registerMultiReplace(): void {
  registerPlugin({
    id: 'multi-replace',
    name: N_('Mehrfach-Ersetzen'),
    description: N_(
      'Wendet eine Liste von Suchen-und-Ersetzen-Paaren auf einmal an — im Tab, in der Auswahl oder in allen offenen Tabs, mit einem Rückgängig-Schritt.',
    ),
    defaultEnabled: true,
    commands: [
      {
        id: 'multi-replace.open',
        title: () => t('Mehrfach-Ersetzen…'),
        run: () => openDialog('multiReplace'),
      },
    ],
  });
}
