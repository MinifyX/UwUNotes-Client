// How long the native UwUNotes takes from "started" to "the file is on screen",
// and how much memory it holds then.
//
//   node scripts/bench-native.mjs [path/to/uwunotes(.exe)] [runs]
//
// Each run starts the editor with a small text file and UWUNOTES_STARTUP_PROBE,
// which makes it write {main, painted, memory} once the file is drawn and quit.
// The first run is the cold start; the median of the rest is the everyday one.
//   main     Rust's `main` began (before it: the loader and DLLs)
//   painted  the first frame with the file in it
//   exit     the process ended
//   memMB    physical memory (working set) at `painted`

import { spawn } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const exe =
  process.argv[2] ??
  join('apps/native/target/release', process.platform === 'win32' ? 'uwunotes.exe' : 'uwunotes');
const runs = Number(process.argv[3] ?? 11);
const work = mkdtempSync(join(tmpdir(), 'uwunotes-bench-'));
const file = join(work, 'probe.json');
const probe = join(work, 'probe.out');
writeFileSync(file, JSON.stringify({ hello: 'UwUNotes', list: [1, 2, 3] }, null, 2) + '\n');

function once() {
  return new Promise((done, fail) => {
    writeFileSync(probe, '');
    const spawned = Date.now();
    const child = spawn(exe, [file], {
      env: { ...process.env, UWUNOTES_STARTUP_PROBE: probe },
      stdio: ['ignore', 'ignore', 'pipe'],
    });
    let stderr = '';
    child.stderr.on('data', (chunk) => (stderr += chunk));
    const timer = setTimeout(() => {
      child.kill();
      fail(new Error('no report within 30 s'));
    }, 30_000);
    child.on('error', fail);
    child.on('exit', (code, signal) => {
      clearTimeout(timer);
      const exited = Date.now();
      const raw = readFileSync(probe, 'utf8').trim();
      if (!raw) {
        fail(new Error(`no report (exit ${code ?? signal}):\n${stderr.slice(-4000)}`));
        return;
      }
      const report = JSON.parse(raw);
      done({
        main: Math.round(report.main - spawned),
        painted: Math.round(report.painted - spawned),
        exit: exited - spawned,
        memMB: Math.round(report.memory / 1024 / 1024),
        // Optional marks from inside the app (`probe_mark`), same clock.
        ...Object.fromEntries(
          Object.entries(report.marks ?? {}).map(([k, v]) => [k, Math.round(v - spawned)]),
        ),
      });
    });
  });
}

const results = [];
try {
  for (let index = 0; index < runs; index++) results.push(await once());
} finally {
  rmSync(work, { recursive: true, force: true });
}

const marks = Object.keys(results[0]).filter(
  (k) => !['main', 'painted', 'exit', 'memMB'].includes(k),
);
const columns = ['main', ...marks, 'painted', 'exit', 'memMB'];
const median = (values) => [...values].sort((a, b) => a - b)[Math.floor(values.length / 2)];
const row = (label, values) => `| ${label} | ${columns.map((c) => values[c]).join(' | ')} |`;
const warm = results.slice(1);
const lines = [
  `| run | ${columns.join(' | ')} |`,
  `|---|${columns.map(() => '---:').join('|')}|`,
  row('first (cold)', results[0]),
  ...(warm.length
    ? [
        row(
          `median of ${warm.length}`,
          Object.fromEntries(columns.map((c) => [c, median(warm.map((r) => r[c]))])),
        ),
      ]
    : []),
];
console.log(lines.join('\n'));
if (process.env.GITHUB_STEP_SUMMARY) {
  writeFileSync(
    process.env.GITHUB_STEP_SUMMARY,
    `### Native start-up (${process.platform}-${process.arch})\n\n${lines.join('\n')}\n`,
    { flag: 'a' },
  );
}
