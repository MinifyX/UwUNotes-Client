#!/usr/bin/env node
// How long UwUNotes takes from "started" to "the file is on screen".
//
//   node scripts/bench-startup.mjs [path/to/uwunotes(.exe)] [runs]
//
// Without a path it takes the release build in target/release. Each run starts
// the editor with a small text file, a fresh settings folder (UWUNOTES_DIR, so
// the editor you work in is neither touched nor asked) and
// UWUNOTES_STARTUP_PROBE, which makes it report its marks and quit as soon as
// the file is drawn. The first run is shown on its own: it is the cold start
// after a reboot; the median of the rest is the everyday start.
//
// Columns are milliseconds since the process was spawned:
//   main     Rust's `run()` began (before it: the loader and DLLs)
//   setupBegin  Tauri's setup starts (plugins are in)
//   setup    Tauri's setup is done (after it: the window and WebView2)
//   page     the WebView started loading the page
//   script   the JavaScript bundle is parsed and running
//   ready    the window's first real frame is committed
//   file     the file from the command line is open and painted
//   exit     the whole process ended

import { spawn } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const root = resolve(import.meta.dirname, '..');
const exe =
  process.argv[2] ??
  join(
    root,
    'target',
    'release',
    process.platform === 'win32' ? 'uwunotes-desktop.exe' : 'uwunotes-desktop',
  );
const runs = Number(process.argv[3] ?? 11);
if (!existsSync(exe)) {
  console.error(
    `No editor at ${exe}. Build one first (pnpm tauri build --no-bundle) or pass its path.`,
  );
  process.exit(1);
}

const work = mkdtempSync(join(tmpdir(), 'uwunotes-bench-'));
const file = join(work, 'notiz.txt');
writeFileSync(file, 'interface Gi0/1\n description Uplink\n'.repeat(200));
const probe = join(work, 'probe.jsonl');

const COLUMNS = ['main', 'setupBegin', 'setup', 'page', 'script', 'ready', 'file', 'exit'];

function once() {
  const dir = mkdtempSync(join(work, 'dir-'));
  return new Promise((done, fail) => {
    const spawned = Date.now();
    const child = spawn(exe, [file], {
      env: { ...process.env, UWUNOTES_DIR: dir, UWUNOTES_STARTUP_PROBE: probe },
      stdio: 'ignore',
    });
    const timer = setTimeout(() => {
      child.kill();
      fail(new Error('no report within 30 s'));
    }, 30_000);
    child.on('error', fail);
    child.on('exit', () => {
      clearTimeout(timer);
      const exited = Date.now();
      const lines = readFileSync(probe, 'utf8').trim().split('\n');
      const report = JSON.parse(lines.at(-1));
      const at = (ms) => Math.round(ms - spawned);
      done({
        main: at(report.main),
        setupBegin: at(report.setupBegin),
        setup: at(report.setup),
        page: at(report.marks.navigation),
        script: at(report.marks.script),
        ready: at(report.marks.ready),
        file: at(report.marks.painted),
        exit: at(exited),
      });
    });
  });
}

const results = [];
try {
  for (let index = 0; index < runs; index++) {
    writeFileSync(probe, '');
    results.push(await once());
  }
} finally {
  // WebView2's helper processes can outlive the editor for a moment and still
  // hold the folder; a leftover in the temp folder is not worth failing over.
  try {
    rmSync(work, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
  } catch {}
}

const median = (values) => {
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.floor(sorted.length / 2)];
};
const row = (label, values) =>
  `| ${label} | ${COLUMNS.map((column) => values[column]).join(' | ')} |`;

const warm = results.slice(1);
const lines = [
  `| run | ${COLUMNS.join(' | ')} |`,
  `|---|${COLUMNS.map(() => '---:').join('|')}|`,
  row('first (cold)', results[0]),
  ...(warm.length
    ? [
        row(
          `median of ${warm.length}`,
          Object.fromEntries(COLUMNS.map((c) => [c, median(warm.map((r) => r[c]))])),
        ),
      ]
    : []),
];
console.log(lines.join('\n'));
if (process.env.GITHUB_STEP_SUMMARY) {
  writeFileSync(
    process.env.GITHUB_STEP_SUMMARY,
    `### Start-up (${process.platform}-${process.arch})\n\n${lines.join('\n')}\n`,
    { flag: 'a' },
  );
}
