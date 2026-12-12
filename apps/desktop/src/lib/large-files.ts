/**
 * Large files: when a file is one, and how it becomes a tab.
 *
 * A large file is a document with an empty stand-in state and `large: true`;
 * `components/LargeFileView.tsx` shows it a screen at a time from Rust. This
 * module is the door both opening paths go through — a fresh open
 * (`lib/files.ts`) and a restored session (`lib/session.ts`) — so the two can
 * never disagree about which view a file gets.
 */

import { largeClose, largeOpen } from './api';
import { openDoc, type DocId } from './documents';
import { getSettings } from './settings';

export function isLargeSize(bytes: number): boolean {
  return bytes >= getSettings().largeFileMb * 1024 * 1024;
}

/** Opens the index in Rust and puts the read-only tab in the store. */
export async function openLargeFile(path: string, name: string, id?: DocId): Promise<DocId> {
  const info = await largeOpen(path);
  return openDoc({
    id,
    path: info.path,
    name,
    text: '',
    encoding: info.encoding,
    lossy: info.lossy,
    // No stamp: the focus check would otherwise "reload" a growing log into
    // the empty stand-in. The view follows the file itself.
    stamp: null,
    large: true,
  });
}

/** Lets Rust drop the index. Called when the view for the path goes away. */
export function closeLargeFile(path: string): void {
  void largeClose(path).catch(() => undefined);
}

/**
 * What the menu asks the large view of the active pane to do. Find and Go to
 * line have nothing to work on in the empty editor behind it.
 */
export type LargeRequest = 'find' | 'gotoLine';

const requestListeners = new Set<(request: LargeRequest) => void>();

export function requestLarge(request: LargeRequest): void {
  for (const listener of requestListeners) listener(request);
}

export function subscribeLargeRequests(listener: (request: LargeRequest) => void): () => void {
  requestListeners.add(listener);
  return () => requestListeners.delete(listener);
}
