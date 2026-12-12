/**
 * The hex view's arithmetic: reading through a block cache, formatting bytes,
 * moving the caret. No imports, so it tests in milliseconds; `hex-view.ts` is
 * the half that talks to documents and the disk.
 */

export const BYTES_PER_ROW = 16;
/** One `read_bytes` call. Matches nothing on the Rust side but stays below its 1 MiB cap. */
export const BLOCK_BYTES = 64 * 1024;
/** Blocks kept around, so scrolling back and forth does not reread the disk. */
const CACHED_BLOCKS = 16;

/**
 * Reads `[offset, offset + len)` out of fixed blocks, fetching each block once
 * and keeping the last {@link CACHED_BLOCKS}. `readBlock` gets block-aligned
 * offsets and may return fewer bytes at the end of the file.
 */
export function blockCache(
  readBlock: (offset: number) => Promise<Uint8Array>,
): (offset: number, len: number) => Promise<Uint8Array> {
  const blocks = new Map<number, Promise<Uint8Array>>();
  const block = (index: number) => {
    let pending = blocks.get(index);
    if (pending) {
      // Re-inserted, so the Map's order is least recently used first.
      blocks.delete(index);
    } else {
      pending = readBlock(index * BLOCK_BYTES);
      // A failed read must not stay cached as the answer forever.
      pending.catch(() => blocks.delete(index));
    }
    blocks.set(index, pending);
    while (blocks.size > CACHED_BLOCKS) blocks.delete(blocks.keys().next().value as number);
    return pending;
  };

  return async (offset, len) => {
    const first = Math.floor(offset / BLOCK_BYTES);
    const last = Math.floor((offset + Math.max(len, 1) - 1) / BLOCK_BYTES);
    const parts: Uint8Array[] = [];
    for (let index = first; index <= last; index += 1) parts.push(await block(index));
    const out = new Uint8Array(parts.reduce((sum, part) => sum + part.length, 0));
    let at = 0;
    for (const part of parts) {
      out.set(part, at);
      at += part.length;
    }
    const start = offset - first * BLOCK_BYTES;
    return out.subarray(start, start + len);
  };
}

/* ── Formatting ────────────────────────────────────────── */

/** Eight hex digits, more once the file needs them. */
export function formatOffset(offset: number, size: number): string {
  const digits = Math.max(8, Math.max(size - 1, 0).toString(16).length);
  return offset.toString(16).toUpperCase().padStart(digits, '0');
}

export function hexByte(byte: number): string {
  return byte.toString(16).toUpperCase().padStart(2, '0');
}

/** Printable ASCII as itself, everything else as a dot — what Notepad++ shows. */
export function asciiChar(byte: number): string {
  return byte >= 0x20 && byte < 0x7f ? String.fromCharCode(byte) : '.';
}

/** "4F 6B 0A". */
export function toHexString(bytes: Uint8Array): string {
  return Array.from(bytes, hexByte).join(' ');
}

/**
 * An offset as typed: `0x1F`, `1Fh` or anything with a letter in it is hex,
 * plain digits are decimal. `null` for anything else.
 */
export function parseOffset(text: string): number | null {
  const typed = text.trim().replace(/[\s_]/g, '');
  let value: number;
  if (/^0x[0-9a-f]+$/i.test(typed)) value = parseInt(typed.slice(2), 16);
  else if (/^[0-9a-f]+h$/i.test(typed)) value = parseInt(typed.slice(0, -1), 16);
  else if (/^\d+$/.test(typed)) value = parseInt(typed, 10);
  else if (/^[0-9a-f]+$/i.test(typed)) value = parseInt(typed, 16);
  else return null;
  return Number.isSafeInteger(value) ? value : null;
}

/* ── Moving around ─────────────────────────────────────── */

/**
 * Where a key moves the caret, or `null` for a key the grid does not handle.
 * `rows` is how many rows a page is.
 */
export function moveCaret(
  caret: number,
  key: string,
  ctrl: boolean,
  size: number,
  rows: number,
): number | null {
  const last = Math.max(size - 1, 0);
  const rowStart = caret - (caret % BYTES_PER_ROW);
  let next: number;
  switch (key) {
    case 'ArrowLeft':
      next = caret - 1;
      break;
    case 'ArrowRight':
      next = caret + 1;
      break;
    case 'ArrowUp':
      next = caret - BYTES_PER_ROW;
      break;
    case 'ArrowDown':
      next = caret + BYTES_PER_ROW;
      break;
    case 'PageUp':
      next = caret - rows * BYTES_PER_ROW;
      break;
    case 'PageDown':
      next = caret + rows * BYTES_PER_ROW;
      break;
    case 'Home':
      next = ctrl ? 0 : rowStart;
      break;
    case 'End':
      next = ctrl ? last : rowStart + BYTES_PER_ROW - 1;
      break;
    default:
      return null;
  }
  // Up from the first row or down from the last stays put rather than
  // jumping to the far end of a row the caret was not in.
  if ((key === 'ArrowUp' || key === 'PageUp') && next < 0) next = caret % BYTES_PER_ROW;
  return Math.min(Math.max(next, 0), last);
}

/** The first row to show so that `row` is on screen, moving as little as possible. */
export function scrollToRow(top: number, row: number, rows: number): number {
  if (row < top) return row;
  if (row >= top + rows) return row - rows + 1;
  return top;
}
