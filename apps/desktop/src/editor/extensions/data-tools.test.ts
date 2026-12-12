import { describe, expect, it } from 'vitest';
import { decodeEntities, encodeEntities } from './data-tools';
import { JsonError, parseJson, printJson } from './json-format';
import { formatXml, xmlProblem } from './xml-format';

describe('JSON formatting', () => {
  it('keeps numbers and strings exactly as written', () => {
    const text = '{"big":12345678901234567890,"f":1.0,"e":1E+3,"s":"a\\u00e4\\n","n":null}';
    const pretty = printJson(parseJson(text), '  ');
    expect(pretty).toBe(
      '{\n  "big": 12345678901234567890,\n  "f": 1.0,\n  "e": 1E+3,\n  "s": "a\\u00e4\\n",\n  "n": null\n}',
    );
    expect(printJson(parseJson(pretty), '')).toBe(text.replace(/,/g, ',').replace(/:/g, ':'));
  });

  it('keeps duplicate keys and sorts on request', () => {
    const node = parseJson('{"b":1,"a":[],"b":2,"c":{}}');
    expect(printJson(node, '')).toBe('{"b":1,"a":[],"b":2,"c":{}}');
    expect(printJson(node, '', true)).toBe('{"a":[],"b":1,"b":2,"c":{}}');
  });

  it('says where it broke', () => {
    for (const [bad, offset] of [
      ['{"a":1,}', 7],
      ['[1 2]', 3],
      ['{"a":tru}', 5],
      ['', 0],
      ['{} x', 3],
    ] as const) {
      try {
        parseJson(bad);
        expect.unreachable(bad);
      } catch (error) {
        expect(error).toBeInstanceOf(JsonError);
        expect((error as JsonError).offset).toBe(offset);
      }
    }
  });

  it('survives deep nesting without a stack overflow', () => {
    expect(() => parseJson('['.repeat(100_000))).toThrow(JsonError);
  });
});

describe('XML formatting', () => {
  it('indents, keeps tags byte for byte and short text inline', () => {
    const text = `<?xml version="1.0"?><root a='1' b="x > y"><item>one</item><empty/><!-- c > d --><list><x/></list><e></e></root>`;
    expect(formatXml(text, '  ')).toBe(
      `<?xml version="1.0"?>\n<root a='1' b="x > y">\n  <item>one</item>\n  <empty/>\n  <!-- c > d -->\n  <list>\n    <x/>\n  </list>\n  <e></e>\n</root>`,
    );
    expect(formatXml(formatXml(text, '  '), '')).toBe(text);
  });

  it('reports XML that is not well-formed', () => {
    expect(xmlProblem('<a><b></a>')).not.toBeNull();
    expect(xmlProblem('<a><b/></a>')).toBeNull();
  });
});

describe('HTML entities', () => {
  it('round-trips and never creates elements', () => {
    const text = `<img src=x onerror="alert(1)"> & 'q'`;
    expect(decodeEntities(encodeEntities(text))).toBe(text);
    expect(decodeEntities('&auml;&#x1F600;&lt;b&gt;')).toBe('ä😀<b>');
  });
});
