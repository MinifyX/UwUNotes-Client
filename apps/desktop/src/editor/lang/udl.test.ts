import { describe, expect, it } from 'vitest';
import { StringStream } from '@codemirror/language';
import { parseUdl, udlParser } from './udl';

const UDL = `<?xml version="1.0" encoding="UTF-8"?>
<NotepadPlus>
  <UserLang name="Cisco IOS" ext="cfg .IOS" udlVersion="2.0">
    <Settings>
      <Global caseIgnored="yes" />
      <Prefix Keywords1="no" Keywords2="yes" />
    </Settings>
    <KeywordLists>
      <Keywords name="Comments">00! 00remark 01 02((EOF)) 03/* 04*/</Keywords>
      <Keywords name="Operators1">. /</Keywords>
      <Keywords name="Keywords1">hostname interface no</Keywords>
      <Keywords name="Keywords2">GigabitEthernet Vlan</Keywords>
      <Keywords name="Delimiters">00" 01\\ 02" 03 04 05</Keywords>
    </KeywordLists>
  </UserLang>
</NotepadPlus>`;

function tokens(text: string) {
  const [spec] = parseUdl(UDL);
  const parser = udlParser(spec!);
  const state = parser.startState!(2);
  const out: [string, string | null][] = [];
  for (const line of text.split('\n')) {
    const stream = new StringStream(line, 2, 2);
    while (!stream.eol()) {
      const style = parser.token(stream, state);
      const piece = line.slice(stream.start, stream.pos);
      if (piece.trim()) out.push([piece, style]);
      stream.start = stream.pos;
    }
  }
  return out;
}

describe('Notepad++ UDL import', () => {
  it('reads the marker lists', () => {
    const [spec] = parseUdl(UDL);
    expect(spec).toMatchObject({
      id: 'udl-cisco-ios',
      extensions: ['cfg', 'ios'],
      caseIgnored: true,
      lineComments: ['!', 'remark'],
      blockComments: [['/*', '*/']],
      delimiters: [{ open: '"', escape: '\\', close: '"' }],
    });
    expect(spec!.keywords.map((group) => [group.token, group.prefix])).toEqual([
      ['keyword', false],
      ['typeName', true],
    ]);
  });

  it('colours keywords, prefixes, comments and strings', () => {
    expect(tokens('HOSTNAME sw01')).toEqual([
      ['HOSTNAME', 'keyword'],
      ['sw01', null],
    ]);
    expect(tokens('interface GigabitEthernet0')).toContainEqual(['GigabitEthernet0', 'typeName']);
    expect(tokens('! a comment')).toEqual([['! a comment', 'comment']]);
    // `remark` only opens a comment as a word of its own.
    expect(tokens('noremark x')[0]).toEqual(['noremark', null]);
    expect(tokens('description "a b" 42')).toEqual([
      ['description', null],
      ['"a b"', 'string'],
      ['42', 'number'],
    ]);
    expect(tokens('/* one\ntwo */ no')).toEqual([
      ['/* one', 'comment'],
      ['two */', 'comment'],
      ['no', 'keyword'],
    ]);
  });

  it('ignores files that are not XML', () => {
    expect(parseUdl('not xml <')).toEqual([]);
  });
});
