/**
 * JSON reformatting without `JSON.parse`.
 *
 * `JSON.parse` + `JSON.stringify` loses things a text editor must keep: a
 * number like `12345678901234567890` comes back as `12345678901234567000`,
 * `1.0` as `1`, and the second of two equal keys silently wins. This parser
 * keeps every number and string exactly as written and every key in order, so
 * formatting a file changes only its whitespace.
 */

import { N_ } from '../../lib/i18n';

export type JsonNode =
  | { kind: 'object'; entries: [string, JsonNode][] }
  | { kind: 'array'; items: JsonNode[] }
  /** A string, number, `true`, `false` or `null`, exactly as it was written. */
  | { kind: 'raw'; text: string };

export class JsonError extends Error {
  constructor(
    message: string,
    /** Offset into the text where it went wrong. */
    readonly offset: number,
  ) {
    super(message);
  }
}

const NUMBER = /-?(?:0|[1-9]\d*)(?:\.\d+)?(?:[eE][+-]?\d+)?/y;
const STRING = /"(?:[^"\\\u0000-\u001f]|\\(?:["\\/bfnrt]|u[0-9a-fA-F]{4}))*"/y;
/** Deep enough for anything real, shallow enough not to blow the stack. */
const MAX_DEPTH = 2_000;

export function parseJson(text: string): JsonNode {
  let pos = 0;

  const fail = (what: string): never => {
    throw new JsonError(what, pos);
  };
  const skip = () => {
    while (pos < text.length && ' \t\n\r﻿'.includes(text[pos]!)) pos += 1;
  };
  const sticky = (pattern: RegExp): string | null => {
    pattern.lastIndex = pos;
    const found = pattern.exec(text);
    if (!found) return null;
    pos += found[0].length;
    return found[0];
  };

  const value = (depth: number): JsonNode => {
    if (depth > MAX_DEPTH) fail(N_('Zu tief verschachtelt'));
    skip();
    const char = text[pos];
    if (char === '{') {
      pos += 1;
      const entries: [string, JsonNode][] = [];
      skip();
      if (text[pos] === '}') {
        pos += 1;
        return { kind: 'object', entries };
      }
      for (;;) {
        skip();
        const key = sticky(STRING) ?? fail(N_('Schlüssel in Anführungszeichen erwartet'));
        skip();
        if (text[pos] !== ':') fail(N_('„:“ erwartet'));
        pos += 1;
        entries.push([key, value(depth + 1)]);
        skip();
        if (text[pos] === ',') {
          pos += 1;
          continue;
        }
        if (text[pos] === '}') {
          pos += 1;
          return { kind: 'object', entries };
        }
        fail(N_('„,“ oder „}“ erwartet'));
      }
    }
    if (char === '[') {
      pos += 1;
      const items: JsonNode[] = [];
      skip();
      if (text[pos] === ']') {
        pos += 1;
        return { kind: 'array', items };
      }
      for (;;) {
        items.push(value(depth + 1));
        skip();
        if (text[pos] === ',') {
          pos += 1;
          continue;
        }
        if (text[pos] === ']') {
          pos += 1;
          return { kind: 'array', items };
        }
        fail(N_('„,“ oder „]“ erwartet'));
      }
    }
    const word = ['true', 'false', 'null'].find((literal) => text.startsWith(literal, pos));
    if (word) {
      pos += word.length;
      return { kind: 'raw', text: word };
    }
    const raw = sticky(STRING) ?? sticky(NUMBER);
    if (raw === null)
      return fail(pos >= text.length ? N_('Unerwartetes Ende') : N_('Wert erwartet'));
    return { kind: 'raw', text: raw };
  };

  const root = value(0);
  skip();
  if (pos < text.length) fail(N_('Text nach dem Ende des JSON'));
  return root;
}

/** `indent` empty = everything on one line. */
export function printJson(node: JsonNode, indent: string, sortKeys = false): string {
  const out: string[] = [];
  const newline = (depth: number) => {
    if (indent) out.push('\n', indent.repeat(depth));
  };
  const walk = (current: JsonNode, depth: number) => {
    if (current.kind === 'raw') {
      out.push(current.text);
      return;
    }
    const [open, close] = current.kind === 'object' ? ['{', '}'] : ['[', ']'];
    const children =
      current.kind === 'object'
        ? sortKeys
          ? [...current.entries].sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
          : current.entries
        : current.items.map((item) => [null, item] as const);
    if (children.length === 0) {
      out.push(open, close);
      return;
    }
    out.push(open);
    children.forEach(([key, child], index) => {
      if (index > 0) out.push(',');
      newline(depth + 1);
      if (key !== null) out.push(key, indent ? ': ' : ':');
      walk(child, depth + 1);
    });
    newline(depth);
    out.push(close);
  };
  walk(node, 0);
  return out.join('');
}

/** Line and column (both from 1) of an offset, for an error message. */
export function lineAndColumn(text: string, offset: number): { line: number; column: number } {
  const before = text.slice(0, offset).split('\n');
  return { line: before.length, column: (before.at(-1)?.length ?? 0) + 1 };
}
