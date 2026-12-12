/**
 * The spell checker's suggestions, drawn as the app's own `ContextMenu`.
 *
 * The plugin in `editor/extensions/spellcheck.ts` decides when the menu opens
 * and what a choice does; this component only renders whatever it currently
 * asks for, the way `PromptHost` renders `lib/prompt.ts`.
 */

import { useSyncExternalStore } from 'react';
import {
  addToDictionary,
  ignoreWord,
  spellMenu,
  subscribeSpellMenu,
} from '../editor/extensions/spellcheck';
import { t, useLanguage } from '../lib/i18n';
import { ContextMenu, type ContextMenuItem } from './ContextMenu';

export function SpellMenuHost() {
  useLanguage();
  const menu = useSyncExternalStore(subscribeSpellMenu, spellMenu);
  if (!menu) return null;

  const { word, suggestions } = menu;
  const items: ContextMenuItem[] =
    suggestions === null
      ? [{ id: 'loading', label: t('Suche Vorschläge …'), disabled: true, run: () => {} }]
      : suggestions.length === 0
        ? [{ id: 'none', label: t('Keine Vorschläge'), disabled: true, run: () => {} }]
        : suggestions.map((suggestion) => ({
            id: `use:${suggestion}`,
            label: suggestion,
            run: () => menu.replace(suggestion),
          }));
  items.push(
    {
      id: 'add',
      label: t('„{word}“ zum Wörterbuch hinzufügen', { word }),
      run: () => addToDictionary(word),
    },
    { id: 'ignore', label: t('Ignorieren'), run: () => ignoreWord(word) },
  );

  return (
    <ContextMenu
      // A fresh menu once the suggestions are in, so the keyboard starts on
      // the first one instead of wherever the placeholder left it.
      key={suggestions === null ? 'loading' : 'ready'}
      x={menu.x}
      y={menu.y}
      label={t('Rechtschreibvorschläge')}
      items={items}
      onClose={menu.close}
    />
  );
}
