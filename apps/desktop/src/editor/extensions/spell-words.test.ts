import { javascript } from '@codemirror/lang-javascript';
import { markdown } from '@codemirror/lang-markdown';
import { EditorState, type Extension } from '@codemirror/state';
import { describe, expect, it } from 'vitest';
import { isCompound } from './spell-compound';
import { checkableWords, wordsIn } from './spell-words';

const words = (text: string) => wordsIn(text).map((word) => word.word);

describe('wordsIn', () => {
  it('finds prose words with their positions', () => {
    expect(wordsIn('Hallo  schöne Welt.')).toEqual([
      { from: 0, to: 5, word: 'Hallo' },
      { from: 7, to: 13, word: 'schöne' },
      { from: 14, to: 18, word: 'Welt' },
    ]);
  });

  it('skips URLs, paths, mails, numbers, acronyms and code names', () => {
    expect(
      words('see https://example.com /usr/bin a@example.test v2 z.B. HTTP myName snake_case ok'),
    ).toEqual(['see', 'ok']);
  });

  it('keeps apostrophes inside a word and splits at hyphens', () => {
    expect(words('don’t E-Mail-Adresse')).toEqual(["don't", 'Mail', 'Adresse']);
  });
});

describe('checkableWords', () => {
  const check = (doc: string, extensions: Extension = []) => {
    const state = EditorState.create({ doc, extensions });
    return checkableWords(state, 0, doc.length).map((word) => word.word);
  };

  it('checks everything in plain text', () => {
    expect(check('const wrng = 1')).toEqual(['const', 'wrng']);
  });

  it('checks only comments and strings in code', () => {
    expect(check('const wrng = "Tetx"; // Kommentr\nfunction foo() {}', javascript())).toEqual([
      'Tetx',
      'Kommentr',
    ]);
  });

  it('skips code and links in Markdown', () => {
    expect(
      check(
        'Ein Satz mit `kodee` und [Link](https://example.com).\n\n```\nnixx\n```\nEnde',
        markdown(),
      ),
    ).toEqual(['Ein', 'Satz', 'mit', 'und', 'Link', 'Ende']);
  });
});

describe('isCompound', () => {
  const known = new Set(['Recht', 'schreib', 'Prüfung', 'Arbeits', 'Platz', 'Haus']);
  const correct = (word: string) => known.has(word);

  it('accepts compounds of known words', () => {
    expect(isCompound('Rechtschreibprüfung', correct)).toBe(true);
    expect(isCompound('Arbeitsplatz', correct)).toBe(true);
  });

  it('rejects words that do not split', () => {
    expect(isCompound('Rechtschriebung', correct)).toBe(false);
    expect(isCompound('Hasu', correct)).toBe(false);
  });
});
