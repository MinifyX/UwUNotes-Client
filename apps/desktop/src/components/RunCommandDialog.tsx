/**
 * Plugins → Befehl ausführen: type a command, run it, or keep it under a name.
 *
 * Opens on the last command run, so "run it again with one change" is one
 * keystroke away. A saved command becomes an entry of its own in the plugin's
 * submenu, which is how it is usually run afterwards — this list is for
 * picking one up to change it, and for deleting it.
 *
 * Decides nothing itself: `lib/run-command.ts` saves, runs and refuses.
 */

import { Button, Field, Segmented, TextInput, Toggle } from '@uwusuite/design';
import { useState } from 'react';
import type { RunShell } from '../lib/api';
import { closeDialog } from '../lib/commands';
import { t, useLanguage } from '../lib/i18n';
import {
  deleteCommand,
  isWindows,
  lastDraft,
  runCommand,
  saveCommand,
  useSavedCommands,
} from '../lib/run-command';
import { toast } from '../lib/toast';
import { Modal } from './Modal';

const PLACEHOLDERS = ['{datei}', '{ordner}', '{name}', '{ext}', '{auswahl}'];

export function RunCommandDialog() {
  useLanguage();
  const saved = useSavedCommands();
  const [command, setCommand] = useState(() => lastDraft().command);
  const [shell, setShell] = useState<RunShell>(() => lastDraft().shell);
  const [saveFirst, setSaveFirst] = useState(() => lastDraft().saveFirst);
  const [name, setName] = useState('');
  const windows = isWindows();
  const draft = { command, shell, saveFirst };
  const ready = command.trim().length > 0;

  const run = () => {
    if (!ready) return;
    // Out of the way first: the output panel is behind this dialog.
    closeDialog();
    void runCommand(draft);
  };

  const save = () => {
    if (!ready || !name.trim()) return;
    const entry = saveCommand(name, draft);
    toast('success', t('„{name}“ steht jetzt im Plugins-Menü.', { name: entry.name }));
    setName('');
  };

  return (
    <Modal
      title={t('Befehl ausführen')}
      onClose={closeDialog}
      footer={
        <>
          <Button variant="ghost" size="sm" type="button" onClick={closeDialog}>
            {t('Abbrechen')}
          </Button>
          <Button
            variant="primary"
            size="sm"
            type="submit"
            form="runcommand-form"
            disabled={!ready}
          >
            {t('Ausführen')}
          </Button>
        </>
      }
    >
      <form
        id="runcommand-form"
        className="runcommand"
        onSubmit={(event) => {
          event.preventDefault();
          run();
        }}
      >
        <Field
          label={t('Befehl')}
          hint={t(
            'Platzhalter: {list}. Sie werden automatisch in Anführungszeichen gesetzt. Läuft im Ordner der Datei.',
            { list: PLACEHOLDERS.join(' ') },
          )}
        >
          {(id, describedBy) => (
            <TextInput
              id={id}
              aria-describedby={describedBy}
              className="runcommand-input"
              value={command}
              spellCheck={false}
              autoComplete="off"
              autoCapitalize="off"
              data-autofocus
              placeholder={windows ? 'python {datei}' : 'python3 {datei}'}
              onChange={(event) => setCommand(event.target.value)}
            />
          )}
        </Field>

        {windows ? (
          <Segmented
            label={t('Shell')}
            value={shell === 'powershell' ? 'powershell' : 'cmd'}
            options={[
              { value: 'cmd', label: 'cmd' },
              { value: 'powershell', label: 'PowerShell' },
            ]}
            onChange={setShell}
          />
        ) : null}

        <Toggle
          label={t('Vorher speichern')}
          description={t('Speichert die Datei, wenn sie Änderungen hat, bevor der Befehl läuft.')}
          checked={saveFirst}
          onChange={setSaveFirst}
        />

        <div className="runcommand-save">
          <Field label={t('Unter einem Namen speichern')}>
            {(id, describedBy) => (
              <TextInput
                id={id}
                aria-describedby={describedBy}
                value={name}
                autoComplete="off"
                placeholder={t('z. B. Python starten')}
                onChange={(event) => setName(event.target.value)}
                onKeyDown={(event) => {
                  // Enter here saves, instead of running the form.
                  if (event.key === 'Enter') {
                    event.preventDefault();
                    save();
                  }
                }}
              />
            )}
          </Field>
          <Button
            variant="secondary"
            size="sm"
            type="button"
            disabled={!ready || !name.trim()}
            onClick={save}
          >
            {t('Speichern')}
          </Button>
        </div>

        {saved.length > 0 ? (
          <section className="runcommand-saved" aria-labelledby="runcommand-saved-title">
            <h3 id="runcommand-saved-title" className="runcommand-saved-title">
              {t('Gespeicherte Befehle')}
            </h3>
            <ul>
              {saved.map((entry) => (
                <li key={entry.id} className="runcommand-saved-row">
                  <span className="runcommand-saved-name">{entry.name}</span>
                  <code className="runcommand-saved-command">{entry.command}</code>
                  <Button
                    variant="ghost"
                    size="sm"
                    type="button"
                    aria-label={t('„{name}“ übernehmen', { name: entry.name })}
                    onClick={() => {
                      setCommand(entry.command);
                      setShell(entry.shell);
                      setSaveFirst(entry.saveFirst);
                      setName(entry.name);
                    }}
                  >
                    {t('Übernehmen')}
                  </Button>
                  <Button
                    variant="ghost"
                    size="sm"
                    type="button"
                    aria-label={t('„{name}“ löschen', { name: entry.name })}
                    onClick={() => deleteCommand(entry.id)}
                  >
                    {t('Löschen')}
                  </Button>
                </li>
              ))}
            </ul>
          </section>
        ) : null}
      </form>
    </Modal>
  );
}
