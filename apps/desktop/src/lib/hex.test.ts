import { describe, expect, it } from 'vitest';
import {
  BLOCK_BYTES,
  asciiChar,
  blockCache,
  formatOffset,
  moveCaret,
  parseOffset,
  scrollToRow,
  toHexString,
} from './hex';

describe('blockCache', () => {
  const size = BLOCK_BYTES * 3 + 100;
  const file = Uint8Array.from({ length: size }, (_, index) => index % 251);

  function counted() {
    const calls: number[] = [];
    const read = blockCache((offset) => {
      calls.push(offset);
      return Promise.resolve(file.subarray(offset, offset + BLOCK_BYTES));
    });
    return { read, calls };
  }

  it('returns the slice asked for, across a block boundary', async () => {
    const { read } = counted();
    const offset = BLOCK_BYTES - 5;
    expect(await read(offset, 10)).toEqual(file.subarray(offset, offset + 10));
  });

  it('reads each block once', async () => {
    const { read, calls } = counted();
    await read(0, 16);
    await read(32, 16);
    await read(BLOCK_BYTES + 1, 4);
    expect(calls).toEqual([0, BLOCK_BYTES]);
  });

  it('returns fewer bytes at the end of the file, none past it', async () => {
    const { read } = counted();
    expect((await read(size - 4, 16)).length).toBe(4);
    expect((await read(size + 100, 16)).length).toBe(0);
  });

  it('forgets a failed read', async () => {
    let fail = true;
    const read = blockCache(() =>
      fail ? Promise.reject(new Error('gone')) : Promise.resolve(new Uint8Array([1, 2])),
    );
    await expect(read(0, 2)).rejects.toThrow('gone');
    fail = false;
    expect(await read(0, 2)).toEqual(new Uint8Array([1, 2]));
  });
});

describe('formatting', () => {
  it('pads offsets to eight digits, more for large files', () => {
    expect(formatOffset(0x1f, 100)).toBe('0000001F');
    expect(formatOffset(0, 2 ** 36)).toBe('000000000');
  });

  it('shows printable ASCII and dots', () => {
    expect([0x41, 0x20, 0x00, 0x7f, 0xff].map(asciiChar).join('')).toBe('A ...');
  });

  it('copies as spaced upper-case hex', () => {
    expect(toHexString(new Uint8Array([0x4f, 0x6b, 0x0a]))).toBe('4F 6B 0A');
  });
});

describe('parseOffset', () => {
  it.each([
    ['0x1F', 31],
    ['1Fh', 31],
    ['ff', 255],
    ['100', 100],
    [' 1_000 ', 1000],
  ])('%s is %d', (typed, expected) => {
    expect(parseOffset(typed)).toBe(expected);
  });

  it('refuses what is not a number', () => {
    expect(parseOffset('')).toBeNull();
    expect(parseOffset('-5')).toBeNull();
    expect(parseOffset('0xzz')).toBeNull();
  });
});

describe('moveCaret', () => {
  const size = 100;
  it('moves by byte, row and page, and stays inside the file', () => {
    expect(moveCaret(5, 'ArrowRight', false, size, 4)).toBe(6);
    expect(moveCaret(0, 'ArrowLeft', false, size, 4)).toBe(0);
    expect(moveCaret(20, 'ArrowUp', false, size, 4)).toBe(4);
    expect(moveCaret(4, 'ArrowUp', false, size, 4)).toBe(4);
    expect(moveCaret(90, 'ArrowDown', false, size, 4)).toBe(99);
    expect(moveCaret(0, 'PageDown', false, size, 4)).toBe(64);
  });

  it('goes to the row ends, or the file ends with Ctrl', () => {
    expect(moveCaret(20, 'Home', false, size, 4)).toBe(16);
    expect(moveCaret(20, 'End', false, size, 4)).toBe(31);
    expect(moveCaret(20, 'End', true, size, 4)).toBe(99);
    expect(moveCaret(20, 'Home', true, size, 4)).toBe(0);
  });

  it('ignores other keys', () => {
    expect(moveCaret(5, 'a', false, size, 4)).toBeNull();
  });
});

describe('scrollToRow', () => {
  it('scrolls only as far as needed', () => {
    expect(scrollToRow(10, 12, 5)).toBe(10);
    expect(scrollToRow(10, 3, 5)).toBe(3);
    expect(scrollToRow(10, 20, 5)).toBe(16);
  });
});
