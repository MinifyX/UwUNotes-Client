import { describe, expect, it } from 'vitest';
import {
  compileSimple,
  compileSimpleSafe,
  describeSimple,
  dollarTemplate,
  expandReplacement,
  identityReplacement,
  matchCase,
  nearMisses,
  parseReplacement,
  patternFromExample,
  regexReplacementToSimple,
  regexToSimple,
  type Compiled,
} from './simple-pattern';

function replaceAll(text: string, find: string, replace: string, preserveCase = false): string {
  const compiled = compileSimple(find) as Compiled;
  const pieces = parseReplacement(replace, compiled.groups);
  let index = 0;
  return text.replace(new RegExp(compiled.source, 'gmiu'), (...args) => {
    const groups = args.slice(0, compiled.groups + 1) as string[];
    return expandReplacement(pieces, groups, index++, preserveCase);
  });
}

describe('compileSimple', () => {
  it('keeps a pattern without blocks literal', () => {
    expect(compileSimple('{"port": 80}')).toBeNull();
    expect(compileSimple('a.b*c')).toBeNull();
  });

  it('renames Cisco interfaces', () => {
    const config = 'interface GigabitEthernet1/0/12\ninterface GigabitEthernet2/0/3';
    expect(replaceAll(config, 'GigabitEthernet{Zahl}/{Zahl}/{Zahl}', 'Gi{1}/{2}/{3}')).toBe(
      'interface Gi1/0/12\ninterface Gi2/0/3',
    );
  });

  it('turns ISO dates into German ones', () => {
    expect(replaceAll('2026-12-01 start', '{Zahl}-{Zahl}-{Zahl}', '{3}.{2}.{1}')).toBe(
      '01.12.2026 start',
    );
  });

  it('escapes literal text, braces included', () => {
    expect(replaceAll('a.b {x} a+b', 'a.b {Wort}', '[{1}]')).toBe('a.b {x} a+b');
    expect(replaceAll('a.b x', 'a.b {Wort}', '[{1}]')).toBe('[x]');
  });

  it('finds addresses', () => {
    const line =
      'ip 192.0.2.10 mac 0011.2233.4455 aa:bb:cc:dd:ee:ff mail a.b@example.com am 12.12.2026';
    expect(replaceAll(line, '{IP}', '<ip>')).toContain('ip <ip> mac');
    expect(replaceAll(line, '{MAC}', '<mac>')).toBe(
      'ip 192.0.2.10 mac <mac> <mac> mail a.b@example.com am 12.12.2026',
    );
    expect(replaceAll(line, '{E-Mail}', '<mail>')).toContain('mail <mail> am');
    expect(replaceAll(line, '{Datum}', '<d>')).toContain('am <d>');
  });

  it('supports digit counts, choices and optional blocks', () => {
    expect(replaceAll('1 22 333 4444', '{Zahl:3}', 'x')).toBe('1 22 x x4');
    expect(replaceAll('1 22 333', '{Zahl:2-3}', 'x')).toBe('1 x x');
    expect(replaceAll('WARN x WARNING y', '{Eins von:WARN|WARNING}', '!')).toBe('! x ! y');
    expect(replaceAll('vlan 10, vlan', 'vlan{Leerzeichen?}{Zahl?}', 'V')).toBe('V, V');
  });

  it('matches anything lazily, and greedily at the end', () => {
    expect(replaceAll('key: a: b', '{Irgendwas}: {Irgendwas}', '{1}|{2}')).toBe('key|a: b');
  });

  it('removes blank lines and trailing spaces', () => {
    expect(replaceAll('a\n\n  \nb  \n', '{Leere Zeile}', '')).toBe('a\nb  \n');
    expect(replaceAll('a  \nb\t\n', '{Leerzeichen}{Zeilenende}', '')).toBe('a\nb\n');
  });

  it('reports an empty choice list', () => {
    expect(compileSimpleSafe('{Eins von:}')).toHaveProperty('error');
  });

  it('flags line-spanning blocks', () => {
    expect((compileSimple('a{Zeilenumbruch}b') as Compiled).multiline).toBe(true);
    expect((compileSimple('a{Zahl}') as Compiled).multiline).toBe(false);
  });

  it('accepts English names', () => {
    expect(compileSimple('{number}')).toEqual(compileSimple('{Zahl}'));
  });
});

describe('replacement', () => {
  it('calculates and keeps leading zeros', () => {
    expect(replaceAll('vlan 20 vlan 007', 'vlan {Zahl}', 'vlan {1+10}')).toBe('vlan 30 vlan 017');
    expect(replaceAll('x 5', 'x {Zahl}', 'x {1-10}')).toBe('x -5');
  });

  it('numbers replacements', () => {
    const pieces = parseReplacement('item{Nr:10}', 0);
    expect(['x', 'x'].map((_, i) => expandReplacement(pieces, ['x'], i))).toEqual([
      'item10',
      'item11',
    ]);
  });

  it('leaves unknown references as text', () => {
    expect(parseReplacement('{3} {x}', 2)).toEqual([
      { kind: 'text', text: '{3} {x}', from: 0, to: 7 },
    ]);
  });

  it('preserves case', () => {
    expect(matchCase('Fehler', 'warnung')).toBe('Warnung');
    expect(matchCase('FEHLER', 'warnung')).toBe('WARNUNG');
    expect(matchCase('fehler', 'Warnung')).toBe('warnung');
    expect(matchCase('iPhone', 'handy')).toBe('handy');
  });

  it('converts to dollar syntax only without arithmetic', () => {
    expect(dollarTemplate(parseReplacement('Gi{1}$', 1))).toBe('Gi${1}$$');
    expect(dollarTemplate(parseReplacement('{1+1}', 1))).toBeNull();
    expect(dollarTemplate(parseReplacement('{Nr}', 1))).toBeNull();
  });
});

describe('helpers', () => {
  it('describes a pattern in words', () => {
    expect(describeSimple('Gi{Zahl}/{Zahl?}')).toBe(
      // The test runs in English, like the jsdom browser it is in.
      'Finds „Gi“, then a number (1), then „/“, then a number (may be missing) (2).',
    );
  });

  it('turns a marked example into a pattern', () => {
    expect(patternFromExample('ip address 192.0.2.10 255.255.255.0')).toBe('ip address {IP} {IP}');
    expect(patternFromExample('vlan 20')).toBe('vlan {Zahl}');
    expect(identityReplacement('vlan {Zahl}{Zeilenende}')).toBe('vlan {1}');
  });

  it('translates common regular expressions', () => {
    expect(regexToSimple('^interface (\\w+)(\\d+)$')).toEqual({
      pattern: '{Zeilenanfang}interface {Wort}{Zahl}{Zeilenende}',
      groups: [1, 2],
    });
    expect(regexToSimple('\\d+\\.(\\d+)')).toEqual({ pattern: '{Zahl}.{Zahl}', groups: [2] });
    expect(regexToSimple('(INFO|WARN) (.*)')?.pattern).toBe('{Eins von:INFO|WARN} {Irgendwas}');
    expect(regexToSimple('(?<=x)a')).toBeNull();
    expect(regexToSimple('[abc]')).toBeNull();
    expect(regexReplacementToSimple('$1-$$-${1}-$&', [2])).toBe('{2}-$-{2}-{0}');
  });

  it('explains near misses', () => {
    const lines = ['Description Uplink', 'description  Drucker'];
    expect(nearMisses('description Uplink', lines, true)[0]?.reason).toMatch(/case/);
    expect(nearMisses('description Drucker', lines, false)[0]).toMatchObject({ line: 2 });
    expect(nearMisses('description Kasse', lines, false)).toEqual([]);
  });
});
