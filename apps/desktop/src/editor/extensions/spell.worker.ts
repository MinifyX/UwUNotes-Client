/**
 * The spell checker's worker: nspell and the dictionaries live here, off the
 * UI thread. Building the German speller takes seconds, and a suggestion
 * search tens of milliseconds — both would be felt while typing.
 *
 * Each dictionary is its own chunk, imported the first time a tab asks for
 * that language. Nothing leaves the device: the dictionaries are part of the
 * app bundle.
 */

import nspell from 'nspell';
import { isCompound } from './spell-compound';
import type { SpellLang } from './spell-words';

export type SpellQuestion =
  { lang: SpellLang; check: string[] } | { lang: SpellLang; suggest: string };
export type SpellRequest = SpellQuestion & { id: number };

export type SpellResponse = { id: number; words?: string[]; error?: string };

const LOADERS: Record<SpellLang, () => Promise<[{ default: string }, { default: string }]>> = {
  de: () =>
    Promise.all([import('dictionary-de/index.aff?raw'), import('dictionary-de/index.dic?raw')]),
  en: () =>
    Promise.all([import('dictionary-en/index.aff?raw'), import('dictionary-en/index.dic?raw')]),
};

const spellers = new Map<SpellLang, Promise<ReturnType<typeof nspell>>>();

function speller(lang: SpellLang) {
  let loading = spellers.get(lang);
  if (!loading) {
    loading = LOADERS[lang]().then(([aff, dic]) => nspell(aff.default, dic.default));
    // A failed load is retried on the next request instead of cached.
    loading.catch(() => spellers.delete(lang));
    spellers.set(lang, loading);
  }
  return loading;
}

self.onmessage = async (event: MessageEvent<SpellRequest>) => {
  const request = event.data;
  let response: SpellResponse;
  try {
    const spell = await speller(request.lang);
    const correct = (word: string) => spell.correct(word);
    if ('suggest' in request) {
      // The German dictionary also knows compound halves like `-set`; nobody means those.
      const words = spell.suggest(request.suggest).filter((word) => !/^-|-$/.test(word));
      response = { id: request.id, words: words.slice(0, 8) };
    } else {
      const wrong = request.check.filter(
        (word) => !correct(word) && !(request.lang === 'de' && isCompound(word, correct)),
      );
      response = { id: request.id, words: wrong };
    }
  } catch (error) {
    response = { id: request.id, error: String(error) };
  }
  self.postMessage(response);
};
