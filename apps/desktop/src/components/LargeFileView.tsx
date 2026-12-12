/**
 * A large file, a screen at a time.
 *
 * The editor is the wrong tool past a few dozen megabytes, so a large file
 * (`lib/large-files.ts`) is shown here instead: Rust counts the lines in the
 * background and hands over the few that fit the pane. There is no document to
 * scroll, so scrolling is the view's own — the wheel, the keys and the bar on
 * the right move a top line, and nothing in the DOM is ever taller than the
 * pane. That is what keeps a fifty-million-line log as quick as a short one.
 *
 * Read-only by design: no highlighting, no editing. What it does have is what
 * a log needs — find (in Rust, across the whole file), go to line, and "follow"
 * for a file that is still being written.
 */

import {
  useCallback,
  useEffect,
  useId,
  useRef,
  useState,
  type KeyboardEvent,
  type ReactNode,
  type WheelEvent,
} from 'react';
import {
  asApiError,
  largeFind,
  largeIndex,
  largeLines,
  largeOpen,
  type LargeHit,
  type LargeInfo,
  type LargeLine,
} from '../lib/api';
import type { DocId } from '../lib/documents';
import { previewStack } from '../lib/editor-fonts';
import { describeApiError } from '../lib/files';
import { t, useLanguage } from '../lib/i18n';
import { subscribeLargeRequests } from '../lib/large-files';
import type { PaneId } from '../lib/layout';
import { useSettings } from '../lib/settings';
import { getWorkspace } from '../lib/workspace';

/** Where each large tab was scrolled to, so a tab switch comes back to it. */
const topByDoc = new Map<DocId, number>();
const FOLLOW_MS = 1_000;

function formatSize(bytes: number): string {
  if (bytes >= 1024 ** 3) return `${(bytes / 1024 ** 3).toFixed(1)} GB`;
  return `${Math.round(bytes / 1024 ** 2)} MB`;
}

const numbers = new Intl.NumberFormat();

export function LargeFileView({ pane, docId, path }: { pane: PaneId; docId: DocId; path: string }) {
  useLanguage();
  const settings = useSettings();
  const isLog = /\.(log|out|txt\.\d+|log\.\d+)$/i.test(path);

  const [info, setInfo] = useState<LargeInfo | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [top, setTop] = useState(() => topByDoc.get(docId) ?? 0);
  const [rows, setRows] = useState<LargeLine[]>([]);
  const [height, setHeight] = useState(0);
  const [follow, setFollow] = useState(isLog);

  const [query, setQuery] = useState('');
  const [regex, setRegex] = useState(false);
  const [caseSensitive, setCaseSensitive] = useState(false);
  const [hit, setHit] = useState<LargeHit | null>(null);
  const [findStatus, setFindStatus] = useState<ReactNode>(null);
  const [busy, setBusy] = useState(false);
  const [gotoValue, setGotoValue] = useState('');
  const [marked, setMarked] = useState<number | null>(null);

  const linesRef = useRef<HTMLDivElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const gotoRef = useRef<HTMLInputElement>(null);
  const wheelRest = useRef(0);
  const linesId = useId();

  const lineHeight = Math.round(settings.fontSize * settings.lineHeight);
  const visible = Math.max(1, Math.floor(height / lineHeight));
  const total = info?.lines ?? 0;
  const maxTop = Math.max(0, total - visible);
  const clampTop = useCallback(
    (value: number) => Math.max(0, Math.min(Math.round(value), maxTop)),
    [maxTop],
  );
  const scrollTo = useCallback((value: number) => setTop(clampTop(value)), [clampTop]);
  /** Puts a line a third of the way down, which is where the eye looks first. */
  const reveal = useCallback(
    (line: number) => {
      if (line < top || line >= top + visible) scrollTo(line - Math.floor(visible / 3));
    },
    [top, visible, scrollTo],
  );

  // For the follow timer, which must not restart on every scroll.
  const topRef = useRef(top);
  topRef.current = top;
  const infoRef = useRef(info);
  infoRef.current = info;

  useEffect(() => {
    topByDoc.set(docId, top);
  }, [docId, top]);

  // Counting: one slice per call until the end, so the numbers move while a
  // big file is still being read. The index outlives the view in Rust, so a
  // tab switch picks up where it was.
  useEffect(() => {
    let stopped = false;
    // A log opens at its end, once the end is known — unless this tab was
    // already scrolled somewhere.
    let wantEnd = isLog && !topByDoc.has(docId);
    const run = async () => {
      try {
        let next = await largeIndex(path).catch(async (failure: unknown) => {
          // Not open any more on the Rust side (a reload of the page): again.
          if (asApiError(failure).kind !== 'other') throw failure;
          return largeOpen(path);
        });
        while (!stopped) {
          setInfo(next);
          setError(null);
          if (next.complete) {
            if (wantEnd) setTop(next.lines);
            wantEnd = false;
            break;
          }
          next = await largeIndex(path);
        }
      } catch (failure) {
        if (!stopped) setError(describeApiError(asApiError(failure), path));
      }
    };
    void run();
    return () => {
      stopped = true;
    };
  }, [path, docId, isLog]);

  // Following: ask for what was appended once a second; stay at the bottom
  // if that is where the reader is.
  useEffect(() => {
    if (!follow || !info?.complete) return;
    const timer = window.setInterval(() => {
      void largeIndex(path)
        .then((next) => {
          const before = infoRef.current;
          setInfo(next);
          if (before && next.lines !== before.lines && topRef.current + visible >= before.lines) {
            setTop(Math.max(0, next.lines - visible));
          }
        })
        .catch((failure: unknown) => setError(describeApiError(asApiError(failure), path)));
    }, FOLLOW_MS);
    return () => window.clearInterval(timer);
  }, [follow, info?.complete, path, visible]);

  // Keeps the top line valid as the file or the pane changes size.
  useEffect(() => {
    if (top > maxTop && info) setTop(maxTop);
  }, [top, maxTop, info]);

  // The lines on screen. A later answer wins; an earlier one that arrives
  // late is dropped.
  useEffect(() => {
    if (!info || height === 0) return;
    let current = true;
    largeLines(path, top, visible + 1)
      .then((next) => {
        if (current) setRows(next);
      })
      .catch((failure: unknown) => {
        if (current) setError(describeApiError(asApiError(failure), path));
      });
    return () => {
      current = false;
    };
  }, [path, top, visible, height, info]);

  useEffect(() => {
    const element = linesRef.current;
    if (!element) return;
    const observer = new ResizeObserver(() => setHeight(element.clientHeight));
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  // Ctrl+F and Ctrl+G from the menu land here when this pane is active.
  useEffect(
    () =>
      subscribeLargeRequests((request) => {
        if (getWorkspace().activePane !== pane) return;
        const target = request === 'find' ? searchRef.current : gotoRef.current;
        target?.focus();
        target?.select();
      }),
    [pane],
  );

  const find = async (backward: boolean) => {
    if (!query) return;
    const from = hit ?? { line: top, start: 0 };
    const column = backward ? from.start : hit ? hit.start + 1 : 0;
    setBusy(true);
    setFindStatus(t('Suche …'));
    try {
      const found = await largeFind(
        path,
        { text: query, regex, caseSensitive, wholeWord: false },
        from.line,
        column,
        backward,
      );
      setHit(found);
      if (found) {
        reveal(found.line);
        setFindStatus(
          found.wrapped
            ? t('Zeile {line}, am anderen Ende weiter', { line: numbers.format(found.line + 1) })
            : t('Zeile {line}', { line: numbers.format(found.line + 1) }),
        );
      } else {
        setFindStatus(t('Nichts gefunden'));
      }
    } catch (failure) {
      setHit(null);
      setFindStatus(describeApiError(asApiError(failure), path));
    } finally {
      setBusy(false);
    }
  };

  const gotoLine = () => {
    const line = Number.parseInt(gotoValue, 10);
    if (!Number.isFinite(line) || total === 0) return;
    const target = Math.max(1, Math.min(line, total)) - 1;
    setMarked(target);
    reveal(target);
    linesRef.current?.focus();
  };

  const onKeyDown = (event: KeyboardEvent) => {
    const page = Math.max(1, visible - 1);
    const moves: Record<string, number> = {
      ArrowDown: top + 1,
      ArrowUp: top - 1,
      PageDown: top + page,
      PageUp: top - page,
    };
    if (event.key in moves) scrollTo(moves[event.key]!);
    else if (event.key === 'Home' && event.ctrlKey) scrollTo(0);
    else if (event.key === 'End' && event.ctrlKey) scrollTo(maxTop);
    else return;
    event.preventDefault();
  };

  const onWheel = (event: WheelEvent) => {
    if (Math.abs(event.deltaX) > Math.abs(event.deltaY) || event.shiftKey) return;
    const pixels = event.deltaMode === 1 ? event.deltaY * lineHeight : event.deltaY;
    wheelRest.current += pixels;
    const lines = Math.trunc(wheelRest.current / lineHeight);
    if (lines === 0) return;
    wheelRest.current -= lines * lineHeight;
    scrollTo(top + lines);
  };

  // The bar on the right: a click jumps, a drag scrubs. Proportional rather
  // than pixel-exact, which is the only thing that works for millions of lines.
  const trackRef = useRef<HTMLDivElement>(null);
  const thumbSize =
    total > 0 ? Math.max(24, (height * visible) / Math.max(total, visible)) : height;
  const thumbTop = maxTop > 0 ? ((height - thumbSize) * top) / maxTop : 0;
  const scrub = (clientY: number) => {
    const track = trackRef.current?.getBoundingClientRect();
    if (!track || track.height <= thumbSize) return;
    const ratio = (clientY - track.top - thumbSize / 2) / (track.height - thumbSize);
    scrollTo(ratio * maxTop);
  };

  const status = info
    ? [
        formatSize(info.stamp.size),
        t('{lines} Zeilen', { lines: numbers.format(info.lines) }),
        info.complete
          ? null
          : t('zähle … {percent} %', {
              percent: Math.floor((info.indexed / Math.max(1, info.stamp.size)) * 100),
            }),
        info.lossy ? t('als UTF-8 angezeigt') : info.encoding,
      ]
        .filter(Boolean)
        .join(' · ')
    : t('Öffne …');

  return (
    <div className="largefile">
      <div className="largefile-bar">
        <span className="largefile-badge">{t('Große Datei, nur lesen')}</span>
        <span className="largefile-status" role="status">
          {error ?? status}
        </span>
        <form
          className="largefile-find"
          role="search"
          onSubmit={(event) => {
            event.preventDefault();
            void find(false);
          }}
        >
          <input
            ref={searchRef}
            className="largefile-input"
            type="search"
            value={query}
            placeholder={t('In der ganzen Datei suchen')}
            aria-label={t('In der ganzen Datei suchen')}
            spellCheck={false}
            onChange={(event) => {
              setQuery(event.target.value);
              setHit(null);
              setFindStatus(null);
            }}
            onKeyDown={(event) => {
              if (event.key === 'Enter' && event.shiftKey) {
                event.preventDefault();
                void find(true);
              } else if (event.key === 'Escape') {
                linesRef.current?.focus();
              }
            }}
          />
          <button
            type="button"
            className="largefile-button"
            aria-label={t('Vorheriger Treffer')}
            title={t('Vorheriger Treffer')}
            disabled={busy || !query}
            onClick={() => void find(true)}
          >
            ↑
          </button>
          <button
            type="submit"
            className="largefile-button"
            aria-label={t('Nächster Treffer')}
            title={t('Nächster Treffer')}
            disabled={busy || !query}
          >
            ↓
          </button>
          <button
            type="button"
            className="largefile-button"
            aria-pressed={caseSensitive}
            title={t('Groß-/Kleinschreibung beachten')}
            onClick={() => {
              setCaseSensitive(!caseSensitive);
              setHit(null);
            }}
          >
            Aa
          </button>
          <button
            type="button"
            className="largefile-button"
            aria-pressed={regex}
            title={t('Regulärer Ausdruck')}
            onClick={() => {
              setRegex(!regex);
              setHit(null);
            }}
          >
            .*
          </button>
          {findStatus ? <span className="largefile-findstatus">{findStatus}</span> : null}
        </form>
        <form
          className="largefile-goto"
          onSubmit={(event) => {
            event.preventDefault();
            gotoLine();
          }}
        >
          <label>
            {t('Zeile')}
            <input
              ref={gotoRef}
              className="largefile-input largefile-line"
              inputMode="numeric"
              value={gotoValue}
              onChange={(event) => setGotoValue(event.target.value.replace(/\D/g, ''))}
            />
          </label>
        </form>
        <button
          type="button"
          className="largefile-button"
          aria-pressed={follow}
          title={t('Neue Zeilen laufend nachladen, wie tail -f')}
          onClick={() => {
            const next = !follow;
            setFollow(next);
            if (next) scrollTo(maxTop);
          }}
        >
          {t('Live verfolgen')}
        </button>
      </div>
      <div className="largefile-body">
        <div
          ref={linesRef}
          id={linesId}
          className="largefile-lines"
          tabIndex={0}
          aria-label={t('Inhalt der Datei')}
          onKeyDown={onKeyDown}
          onWheel={onWheel}
          style={{
            fontFamily: previewStack(settings.fontFamily),
            fontSize: `${settings.fontSize}px`,
            ['--largefile-row' as string]: `${lineHeight}px`,
          }}
        >
          {rows.slice(0, visible + 1).map((row, index) => {
            const number = top + index;
            const match = hit && hit.line === number ? hit : null;
            return (
              <div
                key={number}
                className="largefile-row"
                data-marked={marked === number ? true : undefined}
              >
                <span className="largefile-number" aria-hidden="true">
                  {number + 1}
                </span>
                <span className="largefile-text">
                  {match ? (
                    <>
                      {row.text.slice(0, match.start)}
                      <mark className="largefile-hit">
                        {row.text.slice(match.start, match.end)}
                      </mark>
                      {row.text.slice(match.end)}
                    </>
                  ) : (
                    row.text
                  )}
                  {row.cut ? (
                    <span className="largefile-cut" title={t('Zeile hier gekürzt')}>
                      …
                    </span>
                  ) : null}
                </span>
              </div>
            );
          })}
        </div>
        <div
          ref={trackRef}
          className="largefile-track"
          role="scrollbar"
          aria-controls={linesId}
          aria-orientation="vertical"
          aria-valuemin={1}
          aria-valuemax={Math.max(1, total)}
          aria-valuenow={top + 1}
          onPointerDown={(event) => {
            event.currentTarget.setPointerCapture(event.pointerId);
            scrub(event.clientY);
          }}
          onPointerMove={(event) => {
            if (event.currentTarget.hasPointerCapture(event.pointerId)) scrub(event.clientY);
          }}
        >
          <div
            className="largefile-thumb"
            style={{ height: `${thumbSize}px`, transform: `translateY(${thumbTop}px)` }}
          />
        </div>
      </div>
    </div>
  );
}
