/**
 * Start-up marks for `scripts/bench-startup.mjs`, sent once both halves of the
 * first screen are there: the window drawn (`ready`) and the files from the
 * command line opened (`opened`). The host ignores the report unless the
 * benchmark asked for it, so normal starts pay one IPC call and nothing else.
 */

import { invoke } from '@tauri-apps/api/core';

const marks: Record<string, number> = {};

const now = () => performance.timeOrigin + performance.now();

export function markStartup(name: 'script' | 'ready' | 'opened'): void {
  if (name in marks) return;
  marks[name] = now();
  if (!('ready' in marks && 'opened' in marks)) return;
  // Two frames: the first runs before the paint, the second after it.
  requestAnimationFrame(() =>
    requestAnimationFrame(() => {
      marks.painted = now();
      marks.navigation = performance.timeOrigin;
      void invoke('startup_probe', { marks }).catch(() => undefined);
    }),
  );
}
