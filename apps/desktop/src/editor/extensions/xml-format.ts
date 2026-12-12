/**
 * XML pretty-printing on tokens, not on a DOM.
 *
 * A DOM round trip rewrites what it does not care about: attribute quotes,
 * entity spellings, the order of namespace declarations, the XML declaration.
 * Splitting the text into tags and text and only re-indenting between them
 * keeps every byte of a tag as it was. Text that is not just whitespace stays
 * where it is, so `<a>text</a>` stays on one line.
 */

type Token = { kind: 'open' | 'close' | 'empty' | 'other' | 'text'; text: string };

/** Comments, CDATA, doctype and PIs first, so a `>` inside them does not end a tag. */
const TOKEN =
  /<!--[\s\S]*?-->|<!\[CDATA\[[\s\S]*?\]\]>|<![^>]*>|<\?[\s\S]*?\?>|<\/[^>]+>|<(?:"[^"]*"|'[^']*'|[^'">])+>|[^<]+/g;

function tokenize(text: string): Token[] {
  const tokens: Token[] = [];
  for (const match of text.matchAll(TOKEN)) {
    const value = match[0];
    let kind: Token['kind'];
    if (!value.startsWith('<')) kind = 'text';
    else if (value.startsWith('</')) kind = 'close';
    else if (value.startsWith('<!') || value.startsWith('<?')) kind = 'other';
    else if (value.endsWith('/>')) kind = 'empty';
    else kind = 'open';
    tokens.push({ kind, text: value });
  }
  return tokens;
}

/** `indent` empty = minify: whitespace-only text between tags is dropped. */
export function formatXml(text: string, indent: string): string {
  const tokens = tokenize(text).filter(
    (token) => token.kind !== 'text' || token.text.trim() !== '',
  );
  const out: string[] = [];
  let depth = 0;
  const line = (value: string) => {
    if (indent && out.length > 0) out.push('\n', indent.repeat(Math.max(depth, 0)));
    out.push(value);
  };

  for (let index = 0; index < tokens.length; index += 1) {
    const token = tokens[index]!;
    const next = tokens[index + 1];
    const after = tokens[index + 2];
    if (token.kind === 'open' && next?.kind === 'text' && after?.kind === 'close') {
      // `<name>text</name>` stays one line.
      line(token.text + next.text.trim() + after.text);
      index += 2;
    } else if (token.kind === 'open' && next?.kind === 'close') {
      line(token.text + next.text);
      index += 1;
    } else if (token.kind === 'close') {
      depth -= 1;
      line(token.text);
    } else {
      line(token.kind === 'text' ? token.text.trim() : token.text);
      if (token.kind === 'open') depth += 1;
    }
  }
  return out.join('');
}

/** `null` when well-formed, otherwise the parser's complaint. */
export function xmlProblem(text: string): string | null {
  const parsed = new DOMParser().parseFromString(text, 'application/xml');
  const error = parsed.getElementsByTagName('parsererror')[0];
  return error ? (error.textContent ?? 'XML ist nicht wohlgeformt').trim() : null;
}
