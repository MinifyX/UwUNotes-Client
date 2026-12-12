/**
 * The hex view: where its bytes come from. The arithmetic is in `hex.ts`.
 *
 * Two sources. A tab with a file shows the file as it is on disk, read a block
 * at a time through `read_bytes` — a 1 GB file costs the few blocks on screen,
 * never the whole thing. A tab without one shows the bytes a save would write:
 * its text in its encoding, with its BOM and line endings, encoded in Rust.
 *
 * Like `lib/hash-tool.ts`, the command that opens the dialog leaves its request
 * here, because the dialog slot in `lib/commands.ts` holds a name and nothing
 * else.
 */

import { encodeForDisk, fileStatus, readBytes } from './api';
import { openDialog } from './commands';
import { getDoc } from './documents';
import { t } from './i18n';
import { encodeText } from './text-bytes';
import { toast } from './toast';
import { activeDocId } from './workspace';
import { blockCache, BLOCK_BYTES } from './hex';

/** "Als Hex kopieren" stops here: four megabytes of text on the clipboard is a mistake. */
export const MAX_COPY_BYTES = 1024 * 1024;

export type HexSource = {
  /** File name or tab title, for the dialog's heading. */
  name: string;
  size: number;
  read: (offset: number, len: number) => Promise<Uint8Array>;
  /** Shown above the grid when what is shown is not what the tab shows. */
  note: string | null;
};

/* ── Asking for it ─────────────────────────────────────── */

type Request = { path: string; name: string } | null;
let requested: Request = null;

/** Opens the dialog on a file, or on the active tab when `file` is left out. */
export function openHexView(file?: { path: string; name: string }): void {
  if (!file && activeDocId() === null) {
    toast('info', t('Erst eine Datei öffnen, dann die Hex-Ansicht.'));
    return;
  }
  requested = file ?? null;
  openDialog('hex');
}

/** What the dialog shows, resolved when it opens. */
export async function hexSource(): Promise<HexSource> {
  if (requested) return fileSource(requested.path, requested.name, null);
  const id = activeDocId();
  const doc = id ? getDoc(id) : undefined;
  if (!doc) throw new Error(t('Kein Dokument offen.'));
  const { meta } = doc;
  if (meta.path) {
    return fileSource(
      meta.path,
      meta.name,
      meta.dirty ? t('Zeigt die gespeicherte Datei, ohne die ungespeicherten Änderungen.') : null,
    );
  }
  const bytes = await encodeForDisk(await encodeText(doc.state.doc), meta);
  return {
    name: meta.name,
    size: bytes.length,
    read: (offset, len) => Promise.resolve(bytes.subarray(offset, offset + len)),
    note: t('Noch nicht gespeichert: die Bytes, die Speichern in {encoding} schreiben würde.', {
      encoding: meta.encoding,
    }),
  };
}

async function fileSource(path: string, name: string, note: string | null): Promise<HexSource> {
  const stamp = await fileStatus(path);
  if (!stamp) throw new Error(t('{name} gibt es nicht mehr.', { name }));
  return {
    name,
    size: stamp.size,
    read: blockCache((offset) => readBytes(path, offset, BLOCK_BYTES)),
    note,
  };
}
