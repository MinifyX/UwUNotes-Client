/**
 * ComparePlus's two other comparisons: the current tab against its file on
 * disk (what the unsaved changes are) and against the last git commit (what
 * changed since then).
 *
 * Both open the other text as a tab on the left and run the ordinary pane
 * comparison of `lib/compare.ts`, so the compare bar, F8 and the scroll sync
 * work the same. Walking the differences stays in the View menu, where the
 * plain two-file comparison has always had it.
 */

import { asApiError, gitHeadText, readTextFile, type GitHeadError } from '../../lib/api';
import { compareWithText } from '../../lib/compare';
import { getMeta } from '../../lib/documents';
import { describeApiError } from '../../lib/files';
import { N_, t } from '../../lib/i18n';
import { toast } from '../../lib/toast';
import { activeDocId } from '../../lib/workspace';
import { registerPlugin } from './registry';

/** The active tab, if it has a file; otherwise says why nothing happens. */
function activeFile() {
  const id = activeDocId();
  const meta = id ? getMeta(id) : undefined;
  if (!id || !meta) return null;
  if (!meta.path) {
    toast('info', t('Dieser Tab hat noch keine Datei zum Vergleichen.'));
    return null;
  }
  return { id, path: meta.path, name: meta.name, encoding: meta.encoding };
}

async function compareWithDisk(): Promise<void> {
  const file = activeFile();
  if (!file) return;
  let text: string;
  try {
    text = (await readTextFile(file.path, file.encoding)).text;
  } catch (error) {
    toast('error', describeApiError(asApiError(error), file.path));
    return;
  }
  compareWithText(file.id, text, t('{name} (gespeichert)', { name: file.name }));
}

/** A sentence for each reason Rust gives; see `git_head_text`. */
export function describeGitHeadError(error: unknown): string {
  switch (error as GitHeadError) {
    case 'no-git':
      return t('Git ist nicht installiert oder hier nicht verfügbar.');
    case 'no-repository':
      return t('Diese Datei liegt in keinem Git-Repository.');
    case 'unsafe':
      return t('Dieses Repository startet eigene Programme. UwUNotes liest es deshalb nicht.');
    case 'not-committed':
      return t('Diese Datei ist noch in keinem Commit.');
    case 'too-large':
      return t('Der Git-Stand ist zu groß zum Vergleichen.');
    case 'timeout':
      return t('Git hat nicht rechtzeitig geantwortet.');
    default:
      return t('Der Git-Stand ließ sich nicht lesen.');
  }
}

async function compareWithHead(): Promise<void> {
  const file = activeFile();
  if (!file) return;
  let text: string;
  try {
    text = await gitHeadText(file.path, file.encoding);
  } catch (error) {
    toast('info', describeGitHeadError(error));
    return;
  }
  compareWithText(file.id, text, t('{name} (Git)', { name: file.name }));
}

export function registerCompareTools(): void {
  registerPlugin({
    id: 'compare-tools',
    name: N_('Vergleichen'),
    description: N_(
      'Vergleicht den aktuellen Tab mit der gespeicherten Datei oder mit dem letzten Git-Stand.',
    ),
    defaultEnabled: true,
    commands: [
      {
        id: 'compare-tools.disk',
        title: () => t('Mit gespeicherter Datei vergleichen'),
        run: compareWithDisk,
      },
      {
        id: 'compare-tools.git',
        title: () => t('Mit letztem Git-Stand vergleichen'),
        run: compareWithHead,
      },
    ],
  });
}
