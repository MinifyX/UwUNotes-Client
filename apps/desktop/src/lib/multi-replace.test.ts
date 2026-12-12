import { EditorState } from '@codemirror/state';
import { describe, expect, it, vi } from 'vitest';
import {
  emptyRule,
  parseCsv,
  parseRules,
  ruleErrors,
  rulesToCsv,
  rulesToJson,
  runRules,
  type Rule,
} from './multi-replace';

vi.mock('./toast', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./toast')>();
  return { ...actual, toast: vi.fn(() => 0) };
});

const rule = (find: string, replace: string, extra: Partial<Rule> = {}): Rule => ({
  ...emptyRule(),
  find,
  replace,
  ...extra,
});

function run(text: string, rules: Rule[], ranges?: { from: number; to: number }[]) {
  const state = EditorState.create({ doc: text });
  const result = runRules(state, rules, ranges ?? [{ from: 0, to: text.length }]);
  return { ...result, text: result.changes.apply(state.doc).toString() };
}

describe('running a list of rules', () => {
  it('applies rows top to bottom, each on the result of the one before', () => {
    const result = run('a b a', [rule('a', 'b'), rule('b', 'c')]);
    expect(result.text).toBe('c c c');
    expect(result.counts).toEqual([2, 3]);
    expect(result.total).toBe(5);
  });

  it('treats text as plain by default and honours the per-row options', () => {
    expect(run('a.c abc', [rule('a.c', 'X')]).text).toBe('X abc');
    expect(run('a.c abc', [rule('a.c', 'X', { regex: true })]).text).toBe('X X');
    expect(run('Cat cat', [rule('cat', 'dog', { caseSensitive: true })]).text).toBe('Cat dog');
    expect(run('cat cats', [rule('cat', 'dog', { wholeWord: true })]).text).toBe('dog cats');
    expect(
      run('2026-12-12', [rule('(\\d+)-(\\d+)-(\\d+)', '$3.$2.$1', { regex: true })]).text,
    ).toBe('12.12.2026');
  });

  it('understands the simple notation of the find bar without regex', () => {
    expect(
      run('GigabitEthernet0/1 GigabitEthernet1/12', [
        rule('GigabitEthernet{Zahl}/{Zahl}', 'Gi{1}/{2}'),
      ]).text,
    ).toBe('Gi0/1 Gi1/12');
    expect(run('a a a', [rule('a', 'n{Nr}')]).text).toBe('n1 n2 n3');
    // `$` means nothing outside regex mode.
    expect(run('a', [rule('a', '$1')]).text).toBe('$1');
  });

  it('skips rows that are off or empty', () => {
    const result = run('aaa', [rule('a', 'b', { enabled: false }), rule('', 'x')]);
    expect(result.text).toBe('aaa');
    expect(result.counts).toEqual([null, null]);
  });

  it('keeps the language word characters for later rows', () => {
    const wordChars = EditorState.languageData.of(() => [{ wordChars: '-' }]);
    const state = EditorState.create({ doc: 'a-b a', extensions: wordChars });
    const rules = [rule('x', 'y'), rule('a', 'b', { wholeWord: true })];
    // Changed first so the second row runs on a derived state.
    const result = runRules(state, [rule('b', 'c'), ...rules], [{ from: 0, to: 5 }]);
    expect(result.changes.apply(state.doc).toString()).toBe('a-c b');
  });

  it('stays inside the given ranges, even as earlier rows change their length', () => {
    // Only "a a" in the middle is in range; the first row makes it longer.
    const result = run('a [a a] a', [rule('a', 'xx'), rule('xx', 'y')], [{ from: 3, to: 6 }]);
    expect(result.text).toBe('a [y y] a');
  });

  it('reports unusable patterns instead of throwing', () => {
    expect(ruleErrors([rule('(', '', { regex: true }), rule('(', '')])[0]).toBeTruthy();
    expect(ruleErrors([rule('(', '')])[0]).toBeNull();
  });
});

describe('import and export', () => {
  const rules = [
    rule('a,"b"', 'line\nbreak', { caseSensitive: true }),
    rule('x', '', { enabled: false, regex: true, wholeWord: true }),
  ];

  it('round-trips through JSON and CSV', () => {
    expect(parseRules(rulesToJson(rules))).toEqual(rules);
    expect(parseRules(rulesToCsv(rules))).toEqual(rules);
  });

  it('reads Notepad++ MultiReplace column names', () => {
    const csv = 'Selected,Find,Replace,WholeWord,MatchCase,Regex\n1,foo,bar,0,1,0\n';
    expect(parseRules(csv)).toEqual([rule('foo', 'bar', { caseSensitive: true })]);
  });

  it('parses quoted CSV fields', () => {
    expect(parseCsv('a,"b,""c"""\r\n"x\ny",z')).toEqual([
      ['a', 'b,"c"'],
      ['x\ny', 'z'],
    ]);
  });

  it('refuses files that hold no rows', () => {
    expect(() => parseRules('{ "rules": 3 }')).toThrow();
    expect(() => parseRules('name,value\n1,2')).toThrow();
    expect(() => parseRules('[oops')).toThrow();
  });
});

describe('applying to open documents', () => {
  it('changes the active tab, or every open tab, in one transaction each', async () => {
    vi.resetModules();
    window.localStorage.clear();
    const { openDoc, getDoc } = await import('./documents');
    const { showDocNext, resetWorkspace } = await import('./workspace');
    const { applyRules, previewRules } = await import('./multi-replace');
    resetWorkspace();
    const first = openDoc({ path: null, name: 'Neu 1', text: 'host example.com' });
    const second = openDoc({ path: null, name: 'Neu 2', text: 'example.com example.com' });
    showDocNext(first);
    const rules = [rule('example.com', 'example.org')];

    expect(previewRules(rules, 'all')).toMatchObject({ total: 3, docs: 2, counts: [3] });
    expect(applyRules(rules, 'document')).toBe(1);
    expect(getDoc(first)?.state.doc.toString()).toBe('host example.org');
    expect(getDoc(second)?.state.doc.toString()).toBe('example.com example.com');

    expect(applyRules(rules, 'all')).toBe(2);
    expect(getDoc(second)?.state.doc.toString()).toBe('example.org example.org');
    expect(getDoc(second)?.meta.dirty).toBe(true);

    // The whole list is one undo step.
    const { undo } = await import('@codemirror/commands');
    const before = getDoc(first)!.state;
    const twoRows = [rule('host', 'name'), rule('example.org', 'example.net')];
    expect(applyRules(twoRows, 'document')).toBe(2);
    let undone = getDoc(first)!.state;
    undo({ state: undone, dispatch: (tr) => (undone = tr.state) });
    expect(undone.doc.toString()).toBe(before.doc.toString());

    // Nothing selected: the preview says so instead of a bare zero.
    expect(previewRules(rules, 'selection').noSelection).toBe(true);
  });

  it('keeps saved list names that look like object keys', async () => {
    vi.resetModules();
    window.localStorage.clear();
    const { saveList, savedLists, deleteList } = await import('./multi-replace');
    expect(savedLists().constructor).toBeUndefined();
    saveList('__proto__', [rule('a', 'b')]);
    saveList('constructor', [rule('c', 'd')]);
    expect(Object.keys(savedLists()).sort()).toEqual(['__proto__', 'constructor']);
    expect(savedLists()['__proto__']?.[0]?.find).toBe('a');
    deleteList('__proto__');
    expect(Object.keys(savedLists())).toEqual(['constructor']);
  });
});
