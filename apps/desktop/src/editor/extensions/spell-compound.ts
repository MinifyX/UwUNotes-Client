/**
 * German compounds for the spell checker's worker. Its own file so the worker
 * does not pull CodeMirror in with `spell-words.ts`.
 */

const capitalize = (word: string) => word.charAt(0).toUpperCase() + word.slice(1);

/**
 * Whether `word` is a German compound of known words: `Rechtschreibprüfung` as
 * `Recht` + `schreib` + `Prüfung`. nspell has no Hunspell compounding
 * (COMPOUNDBEGIN/END), and German without compounds is mostly red.
 *
 * shortcut: any split into known parts of 3+ letters passes, so a typo that
 * happens to split into words does too; upgrade to a real Hunspell (WASM) if
 * that shows up in practice.
 */
export function isCompound(word: string, correct: (word: string) => boolean, depth = 0): boolean {
  if (depth > 4 || word.length < (depth ? 3 : 6)) return false;
  // Only the first part keeps the case it is written in; later ones are nouns
  // written small (`…prüfung`) or verbs and adjectives (`…schreib…`).
  const known = (part: string) => correct(part) || (depth > 0 && correct(capitalize(part)));
  if (depth > 0 && known(word)) return true;
  for (let cut = 3; cut <= word.length - 3; cut++) {
    if (known(word.slice(0, cut)) && isCompound(word.slice(cut), correct, depth + 1)) return true;
  }
  return false;
}
