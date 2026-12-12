import { describe, expect, it } from 'vitest';
import { StringStream } from '@codemirror/language';
import { ciscoIosParser, detectCiscoIos } from './cisco-ios';
import { automaticLanguage } from '../languages';
import { detectFileLanguage } from '../../lib/note-language';
import type { DocMeta } from '../../lib/documents';

const CONFIG = `!
version 15.2
!
hostname sw01
!
interface GigabitEthernet0/1
 description Uplink to core
 switchport mode trunk
 no shutdown
!
ip route 0.0.0.0 0.0.0.0 192.0.2.1
!
end
`;

describe('Cisco IOS detection', () => {
  it('recognises a running config', () => {
    expect(detectCiscoIos(CONFIG)).toBe(true);
    expect(detectCiscoIos(CONFIG.replace(/\n/g, '\r\n'))).toBe(true);
  });

  it('needs more than a stray keyword', () => {
    expect(detectCiscoIos('end\nvlan 10\n')).toBe(false);
    expect(detectCiscoIos('Einkaufsliste\n- Milch\n- interface kaufen\n')).toBe(false);
  });

  it('lets content overrule a vague file name only', () => {
    const meta = (path: string) =>
      ({ path, name: path, detectedLanguage: detectFileLanguage(CONFIG) ?? undefined }) as DocMeta;
    expect(automaticLanguage(meta('sw01.txt'))?.id).toBe('cisco-ios');
    expect(automaticLanguage(meta('router.cfg'))?.id).toBe('cisco-ios');
    expect(automaticLanguage(meta('notes.md'))?.id).toBe('markdown');
    expect(automaticLanguage(meta('running-config'))?.id).toBe('cisco-ios');
  });
});

function tokens(text: string): [string, string | null][] {
  const parser = ciscoIosParser;
  const state = parser.startState!(2);
  const out: [string, string | null][] = [];
  for (const line of text.split('\n')) {
    const stream = new StringStream(line, 4, 2);
    while (!stream.eol()) {
      const style = parser.token(stream, state);
      if (stream.pos === stream.start) throw new Error(`stuck in ${line}`);
      if (style) out.push([stream.current().trim(), style]);
      stream.start = stream.pos;
    }
  }
  return out;
}

describe('Cisco IOS highlighting', () => {
  it('colours the parts of a config', () => {
    const seen = tokens(CONFIG);
    expect(seen).toContainEqual(['hostname', 'keyword']);
    expect(seen).toContainEqual(['GigabitEthernet0/1', 'typeName']);
    expect(seen).toContainEqual(['Uplink to core', 'string']);
    expect(seen).toContainEqual(['192.0.2.1', 'number']);
    expect(seen).toContainEqual(['trunk', 'atom']);
    expect(seen).toContainEqual(['!', 'comment']);
  });

  it('keeps a banner as text across lines', () => {
    const seen = tokens('banner motd ^C\ninterface is not a command here\n^C\nhostname r1');
    expect(seen).toContainEqual(['interface is not a command here', 'string']);
    expect(seen).toContainEqual(['hostname', 'keyword']);
  });
});
