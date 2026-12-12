/**
 * The English catalogue: German string → English string, one file per area of
 * the app. See `lib/i18n.ts`.
 */

import app from './app.json';
import chrome from './chrome.json';
import editor from './editor.json';
import files from './files.json';
import focus from './focus.json';
import history from './history.json';
import macros from './macros.json';
import markdown from './markdown.json';
import multiReplace from './multi-replace.json';
import npp from './npp.json';
import nyu from './nyu.json';
import plugins from './plugins.json';
import notes from './notes.json';
import search from './search.json';
import settings from './settings.json';
import updates from './updates.json';

export const EN: Readonly<Record<string, string>> = {
  ...app,
  ...chrome,
  ...files,
  ...editor,
  ...search,
  ...settings,
  ...macros,
  ...npp,
  ...updates,
  ...focus,
  ...markdown,
  ...plugins,
  ...multiReplace,
  ...history,
  ...nyu,
  ...notes,
};
