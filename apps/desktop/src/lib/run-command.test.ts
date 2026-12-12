import { beforeEach, describe, expect, it, vi } from 'vitest';
import {
  appendOutput,
  deleteCommand,
  formatDuration,
  parseSaved,
  saveCommand,
  savedCommands,
  usesFile,
} from './run-command';

describe('appendOutput', () => {
  const plain = (chunks: { stream: string; text: string }[]) =>
    chunks.map(({ stream, text }) => ({ stream, text }));

  it('merges neighbours of the same stream', () => {
    const first = appendOutput([], [{ stream: 'stdout', text: 'a' }], 100);
    const { chunks, dropped } = appendOutput(
      first.chunks,
      [
        { stream: 'stdout', text: 'b' },
        { stream: 'stderr', text: 'c' },
        { stream: 'stderr', text: '' },
      ],
      100,
    );
    expect(plain(chunks)).toEqual([
      { stream: 'stdout', text: 'ab' },
      { stream: 'stderr', text: 'c' },
    ]);
    // The merged piece keeps its key, so React only updates that one span.
    expect(chunks[0]!.key).toBe(first.chunks[0]!.key);
    expect(dropped).toBe(false);
  });

  it('keeps the newest text under the limit and says so', () => {
    const before = appendOutput([], [{ stream: 'stdout', text: '12345' }], 100).chunks;
    const { chunks, dropped } = appendOutput(before, [{ stream: 'stderr', text: 'abcdef' }], 8);
    expect(plain(chunks)).toEqual([
      { stream: 'stdout', text: '45' },
      { stream: 'stderr', text: 'abcdef' },
    ]);
    expect(dropped).toBe(true);
    // The input is not touched: React compares the old state with the new.
    expect(before[0]!.text).toBe('12345');
  });

  it('keeps at most the given number of lines', () => {
    const { chunks, dropped } = appendOutput(
      [],
      [
        { stream: 'stdout', text: 'a\nb\n' },
        { stream: 'stderr', text: 'c\nd' },
      ],
      100,
      2,
    );
    expect(plain(chunks)).toEqual([
      { stream: 'stdout', text: 'b\n' },
      { stream: 'stderr', text: 'c\nd' },
    ]);
    expect(dropped).toBe(true);
  });

  it('splits a flood into pieces with their own keys', () => {
    const { chunks } = appendOutput([], [{ stream: 'stdout', text: 'x'.repeat(150_000) }], 1e6);
    expect(chunks.map((chunk) => chunk.text.length)).toEqual([65_536, 65_536, 18_928]);
    expect(new Set(chunks.map((chunk) => chunk.key)).size).toBe(3);
  });
});

describe('formatDuration', () => {
  it('reads like a person would say it', () => {
    expect(formatDuration(850, 'de-DE')).toBe('850 ms');
    expect(formatDuration(2400, 'de-DE')).toBe('2,4 s');
    expect(formatDuration(2400, 'en-US')).toBe('2.4 s');
    expect(formatDuration(185_000, 'de-DE')).toBe('3:05 min');
  });
});

describe('usesFile', () => {
  it('knows which placeholders need a saved file', () => {
    expect(usesFile('python {datei}')).toBe(true);
    expect(usesFile('cd {ordner}')).toBe(true);
    expect(usesFile('echo {auswahl}')).toBe(false);
    expect(usesFile('Get-ChildItem | % { $_.Name }')).toBe(false);
  });
});

describe('saved commands', () => {
  beforeEach(() => {
    for (const entry of savedCommands()) deleteCommand(entry.id);
  });

  it('drops what cannot run and repairs an unknown shell', () => {
    const raw = JSON.stringify([
      { id: 'a', name: 'Bauen', command: 'make', shell: 'zsh', saveFirst: true },
      { id: 'b', name: 'kaputt' },
      null,
    ]);
    expect(parseSaved(raw)).toEqual([
      { id: 'a', name: 'Bauen', command: 'make', shell: 'sh', saveFirst: true },
    ]);
    expect(parseSaved('{not json')).toEqual([]);
    expect(parseSaved(null)).toEqual([]);
  });

  it('replaces an entry saved again under the same name, and stores the list', () => {
    const setItem = vi.spyOn(Storage.prototype, 'setItem');
    const first = saveCommand('Test', { command: 'a', shell: 'sh', saveFirst: false });
    const second = saveCommand(' test ', { command: 'b', shell: 'sh', saveFirst: true });
    expect(second.id).toBe(first.id);
    expect(savedCommands()).toHaveLength(1);
    expect(savedCommands()[0]).toMatchObject({ name: 'test', command: 'b', saveFirst: true });
    expect(parseSaved(setItem.mock.calls.at(-1)![1])).toEqual(savedCommands());
    setItem.mockRestore();
  });
});
