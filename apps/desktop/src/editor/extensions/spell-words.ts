/**
 * Which words the spell checker looks at, and how a German compound passes.
 *
 * Pure functions, no dictionary and no editor view, so they can be tested and
 * shared between the editor (which picks the words) and the worker (which
 * judges them).
 */

import { ensureSyntaxTree, language, syntaxTree } from '@codemirror/language';
import type { EditorState } from '@codemirror/state';

export type SpellLang = 'de' | 'en';

export type Word = { from: number; to: number; word: string };

/**
 * A whitespace-separated chunk with any of these in it is not prose: a URL, a
 * path, an e-mail address, `snake_case`, a version number, `z.B.`.
 */
const NOT_PROSE = /[\d_@\\/]|\.\p{L}/u;
const WORD = /\p{L}[\p{L}\p{M}]*(?:['’]\p{L}[\p{L}\p{M}]*)*/gu;

/**
 * The words in `text`, positioned from `offset`. Skips what a spell checker
 * only gets wrong: single letters, ALL-CAPS acronyms and camelCase names.
 */
export function wordsIn(text: string, offset = 0): Word[] {
  const words: Word[] = [];
  for (const chunk of text.matchAll(/\S+/g)) {
    if (NOT_PROSE.test(chunk[0])) continue;
    for (const match of chunk[0].matchAll(WORD)) {
      const word = match[0];
      if (word.length < 2 || /\p{Lu}/u.test(word.slice(1))) continue;
      const from = offset + chunk.index + match.index;
      words.push({ from, to: from + word.length, word: word.replace(/’/g, "'") });
    }
  }
  return words;
}

/** Comments and strings in code; `String`, `LineComment`, `comment`, … */
const CODE_PROSE = /comment|string|docstring/i;
/** Markdown that is not prose. */
const MARKDOWN_SKIP =
  /^(FencedCode|CodeBlock|InlineCode|URL|Autolink|HTMLBlock|HTMLTag|LinkLabel|CommentBlock)$/;

/**
 * The words between `from` and `to` that should be checked: everything in
 * plain text, everything but code and links in Markdown, and only comments
 * and strings in any other language.
 */
export function checkableWords(state: EditorState, from: number, to: number): Word[] {
  const lang = state.facet(language);
  if (!lang) return wordsIn(state.sliceDoc(from, to), from);

  // The visible range is usually parsed already; if not, a few ms of parsing
  // beats checking code as prose.
  const tree = ensureSyntaxTree(state, to, 50) ?? syntaxTree(state);
  const ranges: { from: number; to: number }[] = [];
  if (lang.name === 'markdown') {
    let pos = from;
    tree.iterate({
      from,
      to,
      enter(node) {
        if (!MARKDOWN_SKIP.test(node.name)) return;
        if (node.from > pos) ranges.push({ from: pos, to: node.from });
        pos = Math.max(pos, node.to);
        return false;
      },
    });
    if (pos < to) ranges.push({ from: pos, to });
  } else {
    tree.iterate({
      from,
      to,
      enter(node) {
        if (!CODE_PROSE.test(node.name)) return;
        ranges.push({ from: Math.max(from, node.from), to: Math.min(to, node.to) });
        return false;
      },
    });
  }
  return ranges.flatMap((range) => wordsIn(state.sliceDoc(range.from, range.to), range.from));
}
