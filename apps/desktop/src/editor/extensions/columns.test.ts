import { describe, expect, it } from 'vitest';
import {
  alignColumns,
  guessDelimiter,
  numbersIn,
  parseNumber,
  parseSequence,
  sequence,
  sortByKeys,
  splitCells,
  unalignColumns,
} from './columns';

describe('aligning columns', () => {
  it('pads CSV cells, keeps quoted delimiters and lines without one', () => {
    const lines = ['name,city,n', '"Doe, Jane",Berlin,1', '', 'Bob,X,12'];
    const aligned = alignColumns(lines, ',');
    expect(aligned).toEqual([
      'name       ,city  ,n',
      '"Doe, Jane",Berlin,1',
      '',
      'Bob        ,X     ,12',
    ]);
    expect(unalignColumns(aligned, ',')).toEqual(lines);
  });

  it('splits on two or more spaces, keeping indentation and single spaces', () => {
    const lines = [
      'Interface  IP-Address  Status',
      'Gi0/0 192.0.2.1  administratively down',
      '  Lo0   198.51.100.7    up',
    ];
    expect(splitCells(lines[1] ?? '', ' ')).toEqual(['Gi0/0 192.0.2.1', 'administratively down']);
    expect(alignColumns(lines, ' ')).toEqual([
      'Interface        IP-Address    Status',
      'Gi0/0 192.0.2.1  administratively down',
      '  Lo0            198.51.100.7  up',
    ]);
  });

  it('is idempotent and guesses the delimiter used on most lines', () => {
    const lines = ['a\tbb\tc', 'aaa\tb\tc'];
    const once = alignColumns(lines, '\t');
    expect(alignColumns(once, '\t')).toEqual(once);
    expect(guessDelimiter(lines)).toBe('\t');
    expect(guessDelimiter(['a;b,c', 'd;e'])).toBe(';');
    expect(guessDelimiter(['a  b'])).toBe(' ');
  });
});

describe('numbers', () => {
  it('reads German, English and Swiss notation', () => {
    expect(parseNumber('1.234,5')).toBe(1234.5);
    expect(parseNumber('1,234.5')).toBe(1234.5);
    expect(parseNumber("1'234.5")).toBe(1234.5);
    expect(parseNumber('3,5')).toBe(3.5);
    expect(parseNumber('-2')).toBe(-2);
    expect(parseNumber('1.234.567')).toBe(1234567);
    expect(parseNumber('192.0.2.1')).toBeNull();
  });

  it('finds every number in text, skipping IPs', () => {
    expect(numbersIn('3 Stück à 2,50 €, total -1.5 from 192.0.2.1 ok')).toEqual([3, 2.5, -1.5]);
  });

  it('builds sequences with step and leading zeros', () => {
    expect(parseSequence('001 5')).toEqual({ start: 1, step: 5, width: 3 });
    expect(parseSequence('10, -2')).toEqual({ start: 10, step: -2, width: 0 });
    expect(parseSequence('1')).toEqual({ start: 1, step: 1, width: 0 });
    expect(parseSequence('a')).toBeNull();
    expect(sequence(1, 5, 3, 3)).toEqual(['001', '006', '011']);
    expect(sequence(1, -1, 2, 3)).toEqual(['01', '00', '-01']);
  });
});

describe('sorting by keys', () => {
  const lines = ['c 10', 'a 9', 'b -', 'd 100'];
  const keys = ['10', '9', '-', '100'];

  it('sorts numerically with keys without a number at the end', () => {
    expect(sortByKeys(lines, keys, true, false)).toEqual(['a 9', 'c 10', 'd 100', 'b -']);
    expect(sortByKeys(lines, keys, true, true)).toEqual(['d 100', 'c 10', 'a 9', 'b -']);
  });

  it('sorts as text, natural order', () => {
    expect(sortByKeys(lines, ['c', 'a', 'b', 'd'], false, true)).toEqual([
      'd 100',
      'c 10',
      'b -',
      'a 9',
    ]);
    expect(sortByKeys(['x2', 'x10'], ['x10', 'x2'], false, false)).toEqual(['x10', 'x2']);
  });
});
