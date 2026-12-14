/**
 * The find bar: one strip above the editor, never a window over it.
 *
 * A modal find dialog covers the very text it is searching, which is why every
 * editor that ever shipped one eventually replaced it with a bar. Escape closes
 * it and hands the keyboard back to the editor; nothing else in here traps
 * focus, because the user is meant to be able to click into their file mid-search
 * and keep the query where they left it.
 *
 * The matching, the counting and the caret live in `lib/find.ts`. This file
 * renders that state and sends clicks back to it, and it writes no styles: the
 * class names are the contract with the stylesheet.
 */

import {
  useEffect,
  useId,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type ReactNode,
} from 'react';
import { openDialog, useUiState } from '../lib/commands';
import {
  closeFind,
  findNext,
  openFind,
  PREVIEW_CAP,
  replaceAll,
  replaceCurrent,
  revealLine,
  revealMatch,
  selectedText,
  toggleSkipped,
  updateFind,
  useFind,
  type FindState,
  type PreviewRow,
} from '../lib/find';
import {
  BUILTIN_PATTERNS,
  remember,
  removeSaved,
  savePattern,
  usePatterns,
  type FindPattern,
} from '../lib/find-patterns';
import { t, useLanguage } from '../lib/i18n';
import {
  BLOCKS,
  blockSpec,
  blockText,
  capturingBlocks,
  choices,
  compileSimpleSafe,
  describeSimple,
  dollarTemplate,
  escapeRegex,
  hasBlocks,
  identityReplacement,
  parseReplacement,
  patternFromExample,
  regexReplacementToSimple,
  regexToSimple,
  type BlockId,
  type BlockPiece,
} from '../lib/simple-pattern';
import { toast } from '../lib/toast';
import { PatternField, type PatternFieldHandle } from './PatternField';
import { findAllFromBar } from '../lib/project-search';
import { keysText } from '../lib/shortcuts';
import { focusActiveView } from '../lib/views';
import { Icon, ICONS } from '@uwusuite/design';

/**
 * One option toggle: a short glyph, an accessible name, and `aria-pressed` so
 * the state is audible as well as visible.
 *
 * `components/SearchPanel.tsx` uses it too, with its own class family — the two
 * places offer the same four options and should not disagree about what they
 * are called.
 */
export function SearchToggle({
  className,
  glyph,
  label,
  pressed,
  disabled,
  onToggle,
}: {
  className: string;
  glyph: ReactNode;
  label: string;
  pressed: boolean;
  disabled?: boolean;
  onToggle: () => void;
}) {
  return (
    <button
      type="button"
      className={pressed ? `${className} ${className}-on` : className}
      aria-pressed={pressed}
      aria-label={label}
      title={label}
      disabled={disabled}
      onClick={onToggle}
    >
      <span aria-hidden="true">{glyph}</span>
    </button>
  );
}

/** `3 von 17`, or an honest hedge when the count stopped at the cap. */
function countLabel(find: FindState): string {
  if (!find.query || find.error) return '';
  if (find.matches === 0) return t('Keine Treffer');
  if (find.current > 0) {
    return find.capped
      ? t('{index} von über {total}', { index: find.current, total: find.matches })
      : t('{index} von {total}', { index: find.current, total: find.matches });
  }
  return find.capped
    ? t('über {total} Treffer', { total: find.matches })
    : t('{total} Treffer', { total: find.matches });
}

/** Same results, other notation: Einfach → Regex always works. */
function toRegex(find: FindState): Pick<FindState, 'query' | 'replacement' | 'regex'> {
  const compiled = compileSimpleSafe(find.query);
  if (!compiled)
    return {
      query: escapeRegex(find.query),
      replacement: find.replacement.replace(/\$/g, '$$$$'),
      regex: true,
    };
  if ('error' in compiled) return { query: find.query, replacement: find.replacement, regex: true };
  const template = dollarTemplate(parseReplacement(find.replacement, compiled.groups));
  return { query: compiled.source, replacement: template ?? find.replacement, regex: true };
}

/** Regex → Einfach, when the expression is one the blocks can say. */
function toSimple(find: FindState): Pick<FindState, 'query' | 'replacement' | 'regex'> | null {
  if (!find.query) return { query: '', replacement: find.replacement, regex: false };
  const simple = regexToSimple(find.query);
  if (!simple) return null;
  return {
    query: simple.pattern,
    replacement: regexReplacementToSimple(find.replacement, simple.groups),
    regex: false,
  };
}

function switchMode(find: FindState, regex: boolean) {
  if (find.regex === regex) return;
  if (regex) {
    updateFind(toRegex(find));
    return;
  }
  const simple = toSimple(find);
  if (!simple) {
    toast(
      'info',
      t('Diese Regex lässt sich nicht in Bausteine übersetzen. Leere das Feld, um neu anzufangen.'),
    );
    return;
  }
  updateFind(simple);
}

/** A little menu that closes on Escape and on a click elsewhere, without closing the bar. */
function Popup({
  label,
  className,
  onClose,
  children,
}: {
  label: string;
  className?: string;
  onClose: () => void;
  children: ReactNode;
}) {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    box.current?.querySelector<HTMLElement>('button, input')?.focus();
    const away = (event: MouseEvent) => {
      if (!box.current?.contains(event.target as Node)) onClose();
    };
    // Next tick, so the click that opened it does not close it.
    const timer = window.setTimeout(() => document.addEventListener('mousedown', away));
    return () => {
      window.clearTimeout(timer);
      document.removeEventListener('mousedown', away);
    };
  }, [onClose]);
  return (
    <div
      ref={box}
      className={className ? `findbar-popup ${className}` : 'findbar-popup'}
      role="menu"
      aria-label={label}
      onKeyDown={(event) => {
        if (event.key !== 'Escape') return;
        event.preventDefault();
        event.stopPropagation();
        onClose();
      }}
    >
      {children}
    </div>
  );
}

function BlockMenu({ onPick, onClose }: { onPick: (id: BlockId) => void; onClose: () => void }) {
  return (
    <Popup label={t('Baustein einfügen')} onClose={onClose}>
      {BLOCKS.map((spec) => (
        <button
          key={spec.id}
          type="button"
          role="menuitem"
          className="findbar-popup-item"
          onClick={() => onPick(spec.id)}
        >
          <span>{t(spec.label)}</span>
          <small>{t(spec.hint)}</small>
        </button>
      ))}
    </Popup>
  );
}

function PatternMenu({
  find,
  onPick,
  onClose,
}: {
  find: FindState;
  onPick: (pattern: FindPattern) => void;
  onClose: () => void;
}) {
  const { history, saved } = usePatterns();
  const [naming, setNaming] = useState<string | null>(null);
  const entry = (pattern: FindPattern, key: string, removable: boolean) => (
    <div key={key} className="findbar-popup-row">
      <button
        type="button"
        role="menuitem"
        className="findbar-popup-item"
        title={pattern.replacement ? `${pattern.query} → ${pattern.replacement}` : pattern.query}
        onClick={() => onPick(pattern)}
      >
        <span>{pattern.name === pattern.query ? pattern.query : t(pattern.name)}</span>
        {pattern.name !== pattern.query && <small>{pattern.query}</small>}
      </button>
      {removable && (
        <button
          type="button"
          className="findbar-button"
          aria-label={t('„{name}“ entfernen', { name: pattern.name })}
          title={t('Entfernen')}
          onClick={() => removeSaved(pattern.name)}
        >
          <Icon icon={ICONS.close} size="xs" />
        </button>
      )}
    </div>
  );
  return (
    <Popup label={t('Vorlagen')} className="findbar-popup-wide" onClose={onClose}>
      {naming === null ? (
        <button
          type="button"
          role="menuitem"
          className="findbar-popup-item findbar-popup-save"
          disabled={!find.query}
          onClick={() => setNaming('')}
        >
          <span>★ {t('Dieses Muster speichern …')}</span>
        </button>
      ) : (
        <form
          className="findbar-popup-name"
          onSubmit={(event) => {
            event.preventDefault();
            const name = naming.trim();
            if (!name) return;
            savePattern({
              name,
              query: find.query,
              replacement: find.replacement,
              regex: find.regex,
            });
            setNaming(null);
          }}
        >
          <input
            className="findbar-input"
            value={naming}
            placeholder={t('Name, z. B. VLANs umnummerieren')}
            aria-label={t('Name der Vorlage')}
            onChange={(event) => setNaming(event.target.value)}
          />
          <button type="submit" className="findbar-button findbar-button-wide findbar-primary">
            {t('Speichern')}
          </button>
        </form>
      )}
      {saved.length > 0 && <p className="findbar-popup-head">{t('Eigene')}</p>}
      {saved.map((pattern) => entry(pattern, `s-${pattern.name}`, true))}
      {history.length > 0 && <p className="findbar-popup-head">{t('Zuletzt benutzt')}</p>}
      {history.map((pattern, index) => entry(pattern, `h-${index}`, false))}
      <p className="findbar-popup-head">{t('Beispiele')}</p>
      {BUILTIN_PATTERNS.map((pattern) => entry(pattern, `b-${pattern.name}`, false))}
    </Popup>
  );
}

/** Options for one block: may be missing, how many digits, which choices. */
function ChipOptions({
  piece,
  onApply,
  onClose,
}: {
  piece: BlockPiece;
  onApply: (text: string) => void;
  onClose: () => void;
}) {
  const [optional, setOptional] = useState(piece.optional);
  const [arg, setArg] = useState(
    piece.block === 'Eins von' ? choices(piece.arg).join(', ') : piece.arg,
  );
  const spec = blockSpec(piece.block);
  const apply = () => {
    const value =
      piece.block === 'Eins von'
        ? arg
            .split(',')
            .map((choice) => choice.trim())
            .filter(Boolean)
            .join('|')
        : arg.trim();
    onApply(blockText(piece.block, optional, value));
    onClose();
  };
  return (
    <Popup label={t('Baustein anpassen')} className="findbar-chip-options" onClose={onClose}>
      <p className="findbar-popup-head">
        {piece.group > 0 ? `${piece.group} · ` : ''}
        {t(blockSpec(piece.block).label)}
      </p>
      <small className="findbar-hint">{t(spec.hint)}</small>
      {piece.block === 'Zahl' && (
        <label className="findbar-label">
          <span>{t('Stellen (leer = beliebig, z. B. 3 oder 2-4)')}</span>
          <input
            className="findbar-input"
            value={arg}
            onChange={(event) => setArg(event.target.value)}
          />
        </label>
      )}
      {piece.block === 'Eins von' && (
        <label className="findbar-label">
          <span>{t('Möglichkeiten, mit Komma getrennt')}</span>
          <input
            className="findbar-input"
            value={arg}
            placeholder="INFO, WARN, ERROR"
            onChange={(event) => setArg(event.target.value)}
          />
        </label>
      )}
      {spec.captures && (
        <label className="findbar-check">
          <input type="checkbox" checked={optional} onChange={() => setOptional(!optional)} />
          {t('Darf fehlen')}
        </label>
      )}
      <div className="findbar-actions">
        <button
          type="button"
          className="findbar-button findbar-button-wide"
          onClick={() => {
            onApply('');
            onClose();
          }}
        >
          {t('Entfernen')}
        </button>
        <button
          type="button"
          className="findbar-button findbar-button-wide findbar-primary"
          onClick={apply}
        >
          {t('Fertig')}
        </button>
      </div>
    </Popup>
  );
}

function Preview({ find }: { find: FindState }) {
  const rows = find.preview;
  const active = rows.filter((row) => !row.skipped).length;
  const cell = (row: PreviewRow) => (
    <>
      <span className="findbar-preview-line">{row.line}</span>
      <span className="findbar-preview-text">
        {row.text.slice(0, row.start)}
        <del>{row.text.slice(row.start, row.end) || '⏎'}</del>
        {row.insert && <ins>{row.insert}</ins>}
        {row.text.slice(row.end)}
      </span>
    </>
  );
  return (
    <details className="findbar-preview" open>
      <summary>
        {t('Vorschau: {active} von {total} werden ersetzt', {
          active: find.capped || rows.length >= PREVIEW_CAP ? `${active}+` : active,
          total: find.capped ? `${find.matches}+` : find.matches,
        })}
      </summary>
      <ul>
        {rows.map((row) => (
          <li key={row.from} className={row.skipped ? 'findbar-preview-off' : undefined}>
            <input
              type="checkbox"
              checked={!row.skipped}
              aria-label={t('Treffer in Zeile {line} ersetzen', { line: row.line })}
              onChange={() => toggleSkipped(row.from)}
            />
            <button
              type="button"
              onClick={() => revealMatch(row.from, row.to)}
              title={t('Im Text zeigen')}
            >
              {cell(row)}
            </button>
          </li>
        ))}
      </ul>
    </details>
  );
}

/**
 * The search window: Notepad++'s find dialog, cut down to what is used.
 *
 * Three tabs — Suchen, Ersetzen, In Dateien — and two ways to write a search:
 * **Einfach**, with building blocks („Zahl“, „IP-Adresse“ …) drawn as chips
 * and numbered for the replacement, and **Regex** for people who speak it.
 * Einfach is the default and the bar remembers the last one used; switching
 * translates the search both ways, so the results do not change underneath.
 *
 * While replacing, a preview lists every match before and after, each with a
 * tick to leave it out, and a search that finds nothing shows lines that
 * almost match and why. Case, whole words and "only in the selection" are
 * behind **Erweitert**, because nine out of ten searches are a word typed and
 * Enter pressed. When one of them is on while folded away, the button says so
 * with a dot.
 *
 * It floats in the top-right corner of the editor area and is not modal: the
 * text stays visible, clickable and editable behind it.
 */
export function FindBar() {
  useLanguage();
  const ui = useUiState();
  const find = useFind();
  const queryField = useRef<HTMLInputElement>(null);
  const simpleField = useRef<PatternFieldHandle>(null);
  const replaceField = useRef<PatternFieldHandle>(null);
  const errorId = useId();
  const describeId = useId();
  const [advanced, setAdvanced] = useState(false);
  const [menu, setMenu] = useState<'blocks' | 'patterns' | null>(null);
  const [chip, setChip] = useState<BlockPiece | null>(null);

  // The command in `lib/commands.ts` only flips the dialog slot; the window is
  // what turns that into an open search with the selected word already in it.
  useEffect(() => {
    if (ui.dialog === 'find') openFind(false);
    else if (ui.dialog === 'replace') openFind(true);
  }, [ui.dialog]);

  const open = find.open;
  const replaceMode = find.replace;
  const regexMode = find.regex;
  useEffect(() => {
    if (!open) return;
    // Selected rather than merely focused: the usual next move is to type a
    // different query, not to edit the old one by hand.
    if (regexMode) {
      queryField.current?.focus();
      queryField.current?.select();
    } else simpleField.current?.focus(true);
  }, [open, replaceMode, regexMode]);

  if (!find.open) return null;

  const dismiss = () => {
    closeFind();
    focusActiveView();
  };

  const onKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    if (event.key !== 'Escape' || event.defaultPrevented) return;
    event.preventDefault();
    event.stopPropagation();
    dismiss();
  };

  const used = () =>
    remember({ query: find.query, replacement: find.replacement, regex: find.regex });
  const next = (back: boolean) => {
    used();
    findNext(back);
  };
  const all = () => {
    used();
    replaceAll();
  };
  const one = () => {
    used();
    replaceCurrent();
  };

  const nothingToFind = find.query.length === 0 || find.error !== null;
  const optionsOn = find.caseSensitive || find.wholeWord || find.inSelection || find.preserveCase;
  const description = !find.regex && hasBlocks(find.query) ? describeSimple(find.query) : '';
  const numbered = find.regex ? [] : capturingBlocks(find.query);
  const translatable = find.regex && find.query !== '' && regexToSimple(find.query) !== null;

  const fromSelection = () => {
    const example = selectedText();
    if (!example) {
      toast('info', t('Erst im Text etwas markieren, z. B. eine Zeile mit IP-Adresse.'));
      return;
    }
    const pattern = patternFromExample(example);
    updateFind({ query: pattern, replacement: identityReplacement(pattern), regex: false });
  };

  return (
    <div
      className="findbar"
      role="dialog"
      aria-label={t('Suchen und ersetzen')}
      onKeyDown={onKeyDown}
    >
      <div className="findbar-head">
        <div className="findbar-tabs" role="tablist" aria-label={t('Suchen und ersetzen')}>
          <button
            type="button"
            role="tab"
            aria-selected={!find.replace}
            className="findbar-tab"
            onClick={() => openFind(false)}
          >
            {t('Suchen')}
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={find.replace}
            className="findbar-tab"
            onClick={() => openFind(true)}
          >
            {t('Ersetzen')}
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={false}
            className="findbar-tab"
            onClick={() => {
              closeFind();
              openDialog('projectSearch');
            }}
          >
            {t('In Dateien')}
          </button>
        </div>
        <button
          type="button"
          className="findbar-button findbar-close"
          aria-label={t('Suchleiste schließen')}
          title={t('Suchleiste schließen')}
          onClick={dismiss}
        >
          <Icon icon={ICONS.close} />
        </button>
      </div>

      <div className="findbar-mode">
        <div className="findbar-segments" role="group" aria-label={t('Schreibweise')}>
          <button
            type="button"
            aria-pressed={!find.regex}
            className="findbar-segment"
            onClick={() => switchMode(find, false)}
            title={t('Mit Bausteinen wie „Zahl“ oder „IP-Adresse“ suchen')}
          >
            {t('Einfach')}
          </button>
          <button
            type="button"
            aria-pressed={find.regex}
            className="findbar-segment"
            onClick={() => switchMode(find, true)}
            title={t('Reguläre Ausdrücke, für Profis')}
          >
            {t('Regex')}
          </button>
        </div>
        <span className="findbar-anchor">
          <button
            type="button"
            className="findbar-button findbar-button-wide"
            aria-haspopup="menu"
            aria-expanded={menu === 'patterns'}
            onClick={() => setMenu(menu === 'patterns' ? null : 'patterns')}
          >
            {t('Vorlagen')}
            <Icon icon={ICONS.expand} size="xs" />
          </button>
          {menu === 'patterns' && (
            <PatternMenu
              find={find}
              onClose={() => setMenu(null)}
              onPick={(pattern) => {
                setMenu(null);
                updateFind({
                  query: pattern.query,
                  replacement: pattern.replacement,
                  regex: pattern.regex,
                  replace: find.replace || pattern.replacement !== '',
                });
              }}
            />
          )}
        </span>
      </div>

      <div className="findbar-label">
        <span id={`${describeId}-q`}>{t('Suchen nach')}</span>
        {find.regex ? (
          <input
            ref={queryField}
            className="findbar-input"
            type="text"
            value={find.query}
            spellCheck={false}
            autoComplete="off"
            aria-labelledby={`${describeId}-q`}
            aria-invalid={find.error !== null || undefined}
            aria-describedby={find.error ? errorId : undefined}
            onChange={(event) => updateFind({ query: event.target.value })}
            onKeyDown={(event) => {
              if (event.key !== 'Enter') return;
              event.preventDefault();
              next(event.shiftKey);
            }}
          />
        ) : (
          <PatternField
            ref={simpleField}
            kind="find"
            value={find.query}
            label={t('Suchen nach')}
            placeholderText={t('Text oder { für Bausteine')}
            invalid={find.error !== null}
            describedBy={find.error ? errorId : description ? describeId : undefined}
            onChange={(query) => updateFind({ query })}
            onEnter={(shift) => next(shift)}
            onChipClick={setChip}
          />
        )}
      </div>

      {find.regex ? (
        translatable && (
          <div className="findbar-tools">
            <button type="button" className="findbar-link" onClick={() => switchMode(find, false)}>
              {t('In Bausteine übersetzen')}
            </button>
          </div>
        )
      ) : (
        <div className="findbar-tools">
          <span className="findbar-anchor">
            <button
              type="button"
              className="findbar-button findbar-button-wide"
              aria-haspopup="menu"
              aria-expanded={menu === 'blocks'}
              onClick={() => setMenu(menu === 'blocks' ? null : 'blocks')}
            >
              {t('+ Baustein')}
            </button>
            {menu === 'blocks' && (
              <BlockMenu
                onClose={() => setMenu(null)}
                onPick={(id) => {
                  setMenu(null);
                  simpleField.current?.insert(id === 'Eins von' ? '{Eins von:}' : blockText(id));
                  if (id === 'Eins von')
                    toast('info', t('Klick auf „Eins von“, um die Möglichkeiten einzutragen.'));
                }}
              />
            )}
          </span>
          <button
            type="button"
            className="findbar-button findbar-button-wide"
            onClick={fromSelection}
            title={t(
              'Macht aus dem markierten Text ein Muster: Zahlen und Adressen werden Bausteine',
            )}
          >
            {t('Aus Markierung')}
          </button>
        </div>
      )}

      {chip && (
        <ChipOptions
          piece={chip}
          onClose={() => setChip(null)}
          onApply={(text) => simpleField.current?.replaceRange(chip.from, chip.to, text)}
        />
      )}

      {description && !find.error && (
        <p className="findbar-describe" id={describeId}>
          {description}
        </p>
      )}

      {find.replace && (
        <div className="findbar-label">
          <span id={`${describeId}-r`}>{t('Ersetzen durch')}</span>
          {find.regex ? (
            <input
              className="findbar-input"
              type="text"
              value={find.replacement}
              spellCheck={false}
              autoComplete="off"
              aria-labelledby={`${describeId}-r`}
              onChange={(event) => updateFind({ replacement: event.target.value })}
              onKeyDown={(event) => {
                if (event.key !== 'Enter') return;
                event.preventDefault();
                if (event.shiftKey) all();
                else one();
              }}
            />
          ) : (
            <>
              <PatternField
                ref={replaceField}
                kind="replace"
                pattern={find.query}
                value={find.replacement}
                label={t('Ersetzen durch')}
                placeholderText={
                  numbered.length > 0 ? t('z. B. {example}', { example: `…{1}…` }) : ''
                }
                onChange={(replacement) => updateFind({ replacement })}
                onEnter={(shift) => (shift ? all() : one())}
              />
              <div className="findbar-tools">
                {numbered.length > 0 && <span className="findbar-hint">{t('Einsetzen:')}</span>}
                {numbered.map((piece) => (
                  <button
                    key={piece.group}
                    type="button"
                    className="findbar-refbutton"
                    onClick={() => replaceField.current?.insert(`{${piece.group}}`)}
                    title={t('Was „{block}“ gefunden hat, hier wieder einsetzen', {
                      block: t(blockSpec(piece.block).label),
                    })}
                  >
                    <b>{piece.group}</b>
                    {t(blockSpec(piece.block).label)}
                  </button>
                ))}
                <button
                  type="button"
                  className="findbar-refbutton"
                  onClick={() => replaceField.current?.insert('{Nr}')}
                  title={t('Zählt bei jedem Treffer hoch: 1, 2, 3 …')}
                >
                  {t('Nr.')}
                </button>
              </div>
              {numbered.some((piece) => piece.block === 'Zahl') && (
                <p className="findbar-hint">{t('Rechnen geht auch: {1+10} oder {1-1}.')}</p>
              )}
            </>
          )}
        </div>
      )}

      <div className="findbar-status">
        <span className="findbar-count" role="status">
          {countLabel(find)}
          {find.wrapped && <span className="findbar-wrapped"> {t('am anderen Ende weiter')}</span>}
        </span>
      </div>

      {find.error && (
        <p className="findbar-error" id={errorId} role="alert">
          {find.error}
        </p>
      )}

      {find.nearMisses.length > 0 && (
        <div className="findbar-near">
          <p>{t('Fast gefunden: {reason}', { reason: find.nearMisses[0]!.reason })}</p>
          <ul>
            {find.nearMisses.map((miss) => (
              <li key={miss.line}>
                <button type="button" onClick={() => revealLine(miss.line)}>
                  <span className="findbar-preview-line">{miss.line}</span>
                  <span className="findbar-preview-text">{miss.text.slice(0, 200)}</span>
                </button>
              </li>
            ))}
          </ul>
        </div>
      )}

      <div className="findbar-actions">
        <button
          type="button"
          className="findbar-button findbar-button-wide"
          disabled={nothingToFind}
          onClick={() => next(true)}
          title={keysText(['Umschalt', 'Enter'])}
        >
          {t('Zurück')}
        </button>
        <button
          type="button"
          className="findbar-button findbar-button-wide findbar-primary"
          disabled={nothingToFind}
          onClick={() => next(false)}
          title={t('Enter')}
        >
          {t('Weitersuchen')}
        </button>
        {find.replace && (
          <>
            <button
              type="button"
              className="findbar-button findbar-button-wide"
              disabled={nothingToFind}
              onClick={one}
            >
              {t('Ersetzen')}
            </button>
            <button
              type="button"
              className="findbar-button findbar-button-wide"
              disabled={nothingToFind || find.matches === 0}
              onClick={all}
            >
              {t('Alle ersetzen')}
            </button>
          </>
        )}
      </div>

      {find.replace && find.preview.length > 0 && <Preview find={find} />}

      <div className="findbar-actions">
        <button
          type="button"
          className="findbar-button findbar-button-wide"
          disabled={nothingToFind}
          onClick={() => findAllFromBar('current')}
        >
          {t('Alle in dieser Datei')}
        </button>
        <button
          type="button"
          className="findbar-button findbar-button-wide"
          disabled={nothingToFind}
          onClick={() => findAllFromBar('open')}
        >
          {t('Alle in offenen Dateien')}
        </button>
      </div>

      <button
        type="button"
        className="findbar-advanced-toggle"
        aria-expanded={advanced}
        onClick={() => setAdvanced((value) => !value)}
      >
        <Icon icon={advanced ? ICONS.expand : ICONS.next} size="xs" />
        {t('Erweitert')}
        {!advanced && optionsOn ? (
          <span className="findbar-advanced-dot" title={t('Eine erweiterte Option ist an')} />
        ) : null}
      </button>

      {advanced && (
        <div className="findbar-advanced">
          <label>
            <input
              type="checkbox"
              checked={find.caseSensitive}
              onChange={() => updateFind({ caseSensitive: !find.caseSensitive })}
            />
            {t('Groß- und Kleinschreibung beachten')}
          </label>
          <label>
            <input
              type="checkbox"
              checked={find.wholeWord}
              onChange={() => updateFind({ wholeWord: !find.wholeWord })}
            />
            {t('Nur ganze Wörter')}
          </label>
          <label>
            <input
              type="checkbox"
              checked={find.inSelection}
              onChange={() => updateFind({ inSelection: !find.inSelection })}
            />
            {t('Nur in der Auswahl')}
          </label>
          {find.replace && (
            <label>
              <input
                type="checkbox"
                checked={find.preserveCase}
                onChange={() => updateFind({ preserveCase: !find.preserveCase })}
              />
              {t('Groß/klein beim Ersetzen beibehalten (Fehler → Warnung)')}
            </label>
          )}
        </div>
      )}
    </div>
  );
}
