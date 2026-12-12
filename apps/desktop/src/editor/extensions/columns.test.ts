import { EditorSelection, EditorState } from '@codemirror/state';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { toast } from '../../lib/toast';
import { mountEditor, type MountedEditor } from '../../test-support/editor';
import {
  alignColumns,
  guessDelimiter,
  lineBlock,
  numbersIn,
  parseNumber,
  parseSequence,
  sequence,
  sortByKeys,
  splitCells,
  registerColumnTools,
  unalignColumns,
} from './columns';
import { pluginById } from './registry';

vi.mock('../../lib/toast', () => ({ toast: vi.fn() }));
vi.mock('../../lib/prompt', () => ({
  ask: vi.fn(async () => ','),
  askText: vi.fn(async () => '08 1'),
}));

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

  it('only opens a quote at the start of a cell', () => {
    expect(splitCells('5" pipe,x,"a""b,c"', ',')).toEqual(['5" pipe', 'x', '"a""b,c"']);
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
    expect(parseSequence('99999999999999999999')).toBeNull();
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

describe('lineBlock', () => {
  const state = (selection: EditorSelection) =>
    EditorState.create({
      doc: 'a,b\nc,d\ne,f',
      selection,
      extensions: EditorState.allowMultipleSelections.of(true),
    });

  it('takes every line when nothing is selected', () => {
    expect(lineBlock(state(EditorSelection.single(1))).lines).toEqual(['a,b', 'c,d', 'e,f']);
  });

  it('leaves out a line the selection only reaches the start of', () => {
    expect(lineBlock(state(EditorSelection.single(0, 4))).lines).toEqual(['a,b']);
  });
});

describe('commands', () => {
  let editor: MountedEditor | undefined;
  afterEach(() => {
    editor?.dispose();
    vi.mocked(toast).mockClear();
  });

  function run(id: string, doc: string, selection: EditorSelection) {
    registerColumnTools();
    editor = mountEditor(doc, EditorState.allowMultipleSelections.of(true));
    editor.view.dispatch({ selection });
    return pluginById('column-tools')
      ?.commands?.find((command) => command.id === id)
      ?.run();
  }

  it('sorts lines by what a block selection covers', async () => {
    // Column 2 of each line, a block selection one character wide.
    const block = EditorSelection.create([
      EditorSelection.range(2, 3),
      EditorSelection.range(6, 7),
      EditorSelection.range(10, 11),
    ]);
    await run('column-tools.sort-number-ascending', 'a 3\nb 1\nc 2', block);
    expect(editor?.view.state.doc.toString()).toBe('b 1\nc 2\na 3');
  });

  it('aligns the whole document when nothing is selected', async () => {
    await run('column-tools.align', 'a,b\nccc,d', EditorSelection.single(0));
    expect(editor?.view.state.doc.toString()).toBe('a  ,b\nccc,d');
  });

  it('numbers every cursor top to bottom with the width of the start', async () => {
    const cursors = EditorSelection.create([
      EditorSelection.cursor(0),
      EditorSelection.cursor(2),
      EditorSelection.cursor(4),
    ]);
    await run('column-tools.sequence', 'a\nb\nc', cursors);
    expect(editor?.view.state.doc.toString()).toBe('08a\n09b\n10c');
  });

  it('adds up the numbers in the selection', async () => {
    await run('column-tools.sum', '1,5 x 2,5', EditorSelection.single(0, 9));
    expect(toast).toHaveBeenCalledWith('info', expect.stringContaining('4'));
  });
});
