/**
 * Plugins → Befehl ausführen: what the command printed, at the bottom of the
 * editor area.
 *
 * A panel and not a dialog for the same reason as the project search: it
 * streams, and the point is to read it next to the file it is about. Standard
 * error is set apart in the warning colour; the status line says how it ended
 * and is the only part a screen reader announces — the output itself is read
 * on demand, not spoken line by line.
 *
 * It follows the end of the output while the reader is at the end, and stays
 * put once they scroll up to read something.
 */

import { Button, Icon, ICONS } from '@uwusuite/design';
import { useLayoutEffect, useRef } from 'react';
import { t, useLanguage } from '../lib/i18n';
import { cancelRun, clearOutput, closeOutput, formatDuration, useOutput } from '../lib/run-command';

export function OutputPanel() {
  useLanguage();
  const output = useOutput();
  const log = useRef<HTMLPreElement>(null);
  const following = useRef(true);

  useLayoutEffect(() => {
    const element = log.current;
    if (element && following.current) element.scrollTop = element.scrollHeight;
  }, [output.chunks]);

  if (!output.open) return null;

  const { result, error } = output;
  const status = output.running
    ? t('Läuft …')
    : error
      ? t('Nicht gestartet: {error}', { error })
      : result
        ? result.cancelled
          ? t('Abgebrochen nach {time}', { time: formatDuration(result.millis) })
          : result.code === null
            ? t('Beendet ohne Exit-Code nach {time}', { time: formatDuration(result.millis) })
            : t('Exit-Code {code} nach {time}', {
                code: result.code,
                time: formatDuration(result.millis),
              })
        : '';
  const failed = Boolean(error) || (result !== null && result.code !== 0);

  return (
    <section className="outputpanel" aria-labelledby="outputpanel-title">
      <header className="outputpanel-header">
        <h2 className="outputpanel-title" id="outputpanel-title">
          {t('Ausgabe')}
        </h2>
        <code className="outputpanel-command" title={output.command}>
          {output.command}
        </code>
        <span
          className="outputpanel-status"
          data-state={output.running ? 'running' : failed ? 'failed' : 'ok'}
          role="status"
        >
          {status}
        </span>
        {output.running ? (
          <Button variant="secondary" size="sm" type="button" onClick={cancelRun}>
            {t('Abbrechen')}
          </Button>
        ) : null}
        <Button
          variant="ghost"
          size="sm"
          type="button"
          disabled={output.chunks.length === 0}
          onClick={clearOutput}
        >
          {t('Ausgabe leeren')}
        </Button>
        <button
          type="button"
          className="outputpanel-close"
          aria-label={
            output.running ? t('Befehl beenden und Ausgabe schließen') : t('Ausgabe schließen')
          }
          title={
            output.running ? t('Befehl beenden und Ausgabe schließen') : t('Ausgabe schließen')
          }
          onClick={closeOutput}
        >
          <Icon icon={ICONS.close} />
        </button>
      </header>
      {/* Focusable so the keyboard can scroll it; WebKit does not make scrollers focusable. */}
      <pre
        ref={log}
        className="outputpanel-log"
        tabIndex={0}
        aria-label={t('Ausgabe des Befehls')}
        onScroll={(event) => {
          const element = event.currentTarget;
          following.current = element.scrollHeight - element.scrollTop - element.clientHeight < 24;
        }}
      >
        {output.dropped ? (
          <span className="outputpanel-note">
            {t('… ältere Ausgabe verworfen')}
            {'\n'}
          </span>
        ) : null}
        {output.chunks.map((chunk, index) => (
          <span
            key={index}
            className={chunk.stream === 'stderr' ? 'outputpanel-stderr' : undefined}
          >
            {chunk.text}
          </span>
        ))}
        {!output.running && output.chunks.length === 0 && !output.dropped ? (
          <span className="outputpanel-note">{t('Keine Ausgabe.')}</span>
        ) : null}
      </pre>
    </section>
  );
}
