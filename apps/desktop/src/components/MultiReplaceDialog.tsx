/**
 * Plugins → Mehrfach-Ersetzen: the list of rows, where they run, the saved
 * lists and the import/export of a list as JSON or CSV.
 *
 * It decides nothing itself: matching, counting, applying and the file formats
 * all live in `lib/multi-replace.ts`. The count beside each row is a preview,
 * worked out against the documents as they are now, before anything changes.
 */

import { Button, Segmented, Select } from '@uwusuite/design';
import { useDeferredValue, useId, useMemo, useState } from 'react';
import { asApiError, pickFiles, pickSavePath, readTextFile, writeTextFile } from '../lib/api';
import { closeDialog } from '../lib/commands';
import { describeApiError, dialogFilterLabels } from '../lib/files';
import { REPLACE_CAP } from '../lib/find';
import { t, useLanguage } from '../lib/i18n';
import {
  applyRules,
  deleteList,
  emptyRule,
  parseRules,
  previewRules,
  ruleErrors,
  rulesToCsv,
  rulesToJson,
  saveList,
  savedLists,
  setWorkingRules,
  workingRules,
  type Rule,
  type Scope,
} from '../lib/multi-replace';
import { ask, askText } from '../lib/prompt';
import { toast } from '../lib/toast';
import { SearchToggle } from './FindBar';
import { Modal } from './Modal';

export function MultiReplaceDialog() {
  useLanguage();
  const [rules, setRulesState] = useState<Rule[]>(workingRules);
  const [scope, setScope] = useState<Scope>('document');
  const [lists, setLists] = useState(savedLists);
  const [picked, setPicked] = useState('');
  const captionId = useId();
  const errorsId = useId();

  const setRules = (next: Rule[]) => {
    setWorkingRules(next);
    setRulesState(next);
  };
  const patch = (index: number, change: Partial<Rule>) =>
    setRules(rules.map((rule, at) => (at === index ? { ...rule, ...change } : rule)));

  // Counting runs over every reached document; typing stays responsive.
  const deferred = useDeferredValue(rules);
  const preview = useMemo(() => previewRules(deferred, scope), [deferred, scope]);
  const errors = useMemo(() => ruleErrors(rules), [rules]);
  const firstError = errors.find((error) => error !== null) ?? null;
  const names = Object.keys(lists).sort((a, b) => a.localeCompare(b));
  const chosen = names.includes(picked) ? picked : (names[0] ?? '');

  const apply = () => {
    if (applyRules(rules, scope) > 0) closeDialog();
  };

  const save = async () => {
    const name = (
      await askText(t('Liste speichern'), undefined, {
        value: chosen,
        label: t('Name der Liste'),
        confirm: t('Speichern'),
      })
    )?.trim();
    if (!name) return;
    if (lists[name]) {
      const choice = await ask(t('Liste „{name}“ ersetzen?', { name }), undefined, [
        { id: 'replace', label: t('Ersetzen'), tone: 'danger' },
        { id: 'cancel', label: t('Abbrechen'), tone: 'quiet' },
      ]);
      if (choice !== 'replace') return;
    }
    saveList(name, rules);
    setLists(savedLists());
    setPicked(name);
    toast('success', t('Liste „{name}“ gespeichert.', { name }));
  };

  const remove = async () => {
    if (!chosen) return;
    const choice = await ask(
      t('Liste „{name}“ löschen?', { name: chosen }),
      t('Das lässt sich nicht rückgängig machen.'),
      [
        { id: 'delete', label: t('Löschen'), tone: 'danger' },
        { id: 'cancel', label: t('Abbrechen'), tone: 'quiet' },
      ],
    );
    if (choice !== 'delete') return;
    deleteList(chosen);
    setLists(savedLists());
  };

  const importFile = async () => {
    const [path] = await pickFiles(dialogFilterLabels()).catch(() => []);
    if (!path) return;
    try {
      const file = await readTextFile(path);
      setRules(parseRules(file.text));
    } catch (error) {
      toast(
        'error',
        error instanceof Error ? error.message : describeApiError(asApiError(error), path),
      );
    }
  };

  const exportFile = async (format: 'json' | 'csv') => {
    const path = await pickSavePath(
      format === 'json' ? 'ersetzungen.json' : 'ersetzungen.csv',
      null,
      dialogFilterLabels(),
    ).catch(() => null);
    if (!path) return;
    try {
      await writeTextFile({
        path,
        text: format === 'json' ? rulesToJson(rules) : rulesToCsv(rules),
        encoding: 'UTF-8',
        bom: false,
        eol: format === 'json' ? 'lf' : 'crlf',
        expectedStamp: null,
        allowUnmappable: false,
      });
      toast('success', t('Liste exportiert.'));
    } catch (error) {
      toast('error', describeApiError(asApiError(error), path));
    }
  };

  const countText = (index: number) => {
    const count = preview.counts[index];
    if (errors[index]) return t('Fehler');
    if (count === null || count === undefined) return '–';
    return String(count);
  };

  return (
    <Modal
      title={t('Mehrfach-Ersetzen')}
      onClose={closeDialog}
      wide
      footer={
        <>
          <Button variant="secondary" size="sm" type="button" onClick={closeDialog}>
            {t('Schließen')}
          </Button>
          <Button
            variant="primary"
            size="sm"
            type="button"
            disabled={preview.total === 0 || firstError !== null}
            onClick={apply}
          >
            {preview.capped
              ? t('Alle ersetzen')
              : t('Alle ersetzen ({count})', { count: preview.total })}
          </Button>
        </>
      }
    >
      <div className="multireplace">
        <div className="multireplace-scope">
          <span className="multireplace-label" aria-hidden="true">
            {t('Ziel')}
          </span>
          <Segmented
            label={t('Ziel')}
            value={scope}
            options={[
              { value: 'document', label: t('Aktueller Tab') },
              { value: 'selection', label: t('Auswahl') },
              { value: 'all', label: t('Alle offenen Tabs') },
            ]}
            onChange={setScope}
          />
        </div>

        <div
          className="multireplace-table-wrap"
          role="region"
          aria-labelledby={captionId}
          tabIndex={0}
        >
          <table className="multireplace-table">
            <caption id={captionId} className="multireplace-caption">
              {t('Ersetzungen, von oben nach unten angewendet')}
            </caption>
            <thead>
              <tr>
                <th scope="col">{t('An')}</th>
                <th scope="col">{t('Suchen')}</th>
                <th scope="col">{t('Ersetzen durch')}</th>
                <th scope="col">{t('Optionen')}</th>
                <th scope="col">{t('Treffer')}</th>
                <th scope="col">
                  <span className="multireplace-sr">{t('Entfernen')}</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {rules.map((rule, index) => {
                const row = index + 1;
                return (
                  <tr key={index} data-off={rule.enabled ? undefined : ''}>
                    <td>
                      <input
                        type="checkbox"
                        checked={rule.enabled}
                        aria-label={t('Zeile {row} anwenden', { row })}
                        onChange={() => patch(index, { enabled: !rule.enabled })}
                      />
                    </td>
                    <td>
                      <input
                        type="text"
                        className="multireplace-input"
                        value={rule.find}
                        spellCheck={false}
                        autoComplete="off"
                        data-autofocus={index === 0 ? true : undefined}
                        aria-label={t('Zeile {row}: suchen', { row })}
                        aria-invalid={errors[index] ? true : undefined}
                        aria-describedby={errors[index] ? errorsId : undefined}
                        onChange={(event) => patch(index, { find: event.target.value })}
                      />
                    </td>
                    <td>
                      <input
                        type="text"
                        className="multireplace-input"
                        value={rule.replace}
                        spellCheck={false}
                        autoComplete="off"
                        aria-label={t('Zeile {row}: ersetzen durch', { row })}
                        onChange={(event) => patch(index, { replace: event.target.value })}
                      />
                    </td>
                    <td>
                      <div className="multireplace-toggles">
                        <SearchToggle
                          className="searchpanel-toggle"
                          glyph="Aa"
                          label={t('Groß- und Kleinschreibung beachten')}
                          pressed={rule.caseSensitive}
                          onToggle={() => patch(index, { caseSensitive: !rule.caseSensitive })}
                        />
                        <SearchToggle
                          className="searchpanel-toggle"
                          glyph="ab"
                          label={t('Nur ganze Wörter')}
                          pressed={rule.wholeWord}
                          onToggle={() => patch(index, { wholeWord: !rule.wholeWord })}
                        />
                        <SearchToggle
                          className="searchpanel-toggle"
                          glyph=".*"
                          label={t('Regulärer Ausdruck')}
                          pressed={rule.regex}
                          onToggle={() => patch(index, { regex: !rule.regex })}
                        />
                      </div>
                    </td>
                    <td className="multireplace-count">{countText(index)}</td>
                    <td>
                      <button
                        type="button"
                        className="multireplace-remove"
                        aria-label={t('Zeile {row} entfernen', { row })}
                        title={t('Entfernen')}
                        onClick={() =>
                          setRules(
                            rules.length > 1
                              ? rules.filter((_, at) => at !== index)
                              : [emptyRule()],
                          )
                        }
                      >
                        <span aria-hidden="true">×</span>
                      </button>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>

        <div className="multireplace-row">
          <button type="button" onClick={() => setRules([...rules, emptyRule()])}>
            {t('Zeile hinzufügen')}
          </button>
          <p className="multireplace-summary" role="status">
            {preview.noSelection
              ? t('Für „nur in Auswahl“ zuerst Text markieren.')
              : preview.capped
                ? t('Mehr als {count} Treffer — bitte die Suche eingrenzen.', {
                    count: REPLACE_CAP,
                  })
                : scope === 'all'
                  ? t('{count} Treffer in {docs} Dateien', {
                      count: preview.total,
                      docs: preview.docs,
                    })
                  : t('{count} Treffer', { count: preview.total })}
          </p>
        </div>

        {firstError ? (
          <p className="multireplace-error" id={errorsId} role="alert">
            {firstError}
          </p>
        ) : null}

        <fieldset className="multireplace-lists">
          <legend className="multireplace-label">{t('Gespeicherte Listen')}</legend>
          {names.length > 0 ? (
            <Select
              className="multireplace-select"
              value={chosen}
              aria-label={t('Gespeicherte Liste')}
              onChange={(event) => setPicked(event.target.value)}
            >
              {names.map((name) => (
                <option key={name} value={name}>
                  {name}
                </option>
              ))}
            </Select>
          ) : (
            <span className="multireplace-empty">{t('Noch keine gespeicherten Listen.')}</span>
          )}
          <button
            type="button"
            disabled={!chosen}
            onClick={() => setRules((lists[chosen] ?? []).map((rule) => ({ ...rule })))}
          >
            {t('Laden')}
          </button>
          <button type="button" disabled={!chosen} onClick={() => void remove()}>
            {t('Löschen')}
          </button>
          <button type="button" onClick={() => void save()}>
            {t('Speichern…')}
          </button>
        </fieldset>

        <div className="multireplace-row">
          <button type="button" onClick={() => void importFile()}>
            {t('Importieren…')}
          </button>
          <button type="button" onClick={() => void exportFile('json')}>
            {t('Als JSON exportieren…')}
          </button>
          <button type="button" onClick={() => void exportFile('csv')}>
            {t('Als CSV exportieren…')}
          </button>
        </div>
      </div>
    </Modal>
  );
}
