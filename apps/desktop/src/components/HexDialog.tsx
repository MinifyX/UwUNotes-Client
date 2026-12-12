/**
 * Plugins → Hex-Ansicht: offset, sixteen bytes in hex, the same sixteen as
 * ASCII — Notepad++'s HEX-Editor, for looking only.
 *
 * Only the rows on screen exist. The scrollbar is a spacer whose height is
 * capped, because a 1 GB file at 22 px a row is far taller than any webview
 * will lay out; the scroll position is mapped onto the row number instead, and
 * the wheel and the keyboard move by rows so that the mapping never shows.
 * Bytes come from `lib/hex-view.ts`, which reads the disk a block at a time.
 */

import { useEffect, useId, useRef, useState, type KeyboardEvent, type MouseEvent } from 'react';
import { closeDialog } from '../lib/commands';
import {
  asciiChar,
  BYTES_PER_ROW,
  formatOffset,
  hexByte,
  moveCaret,
  parseOffset,
  scrollToRow,
  toHexString,
} from '../lib/hex';
import { hexSource, MAX_COPY_BYTES, type HexSource } from '../lib/hex-view';
import { t, useLanguage } from '../lib/i18n';
import { toast } from '../lib/toast';
import { Modal } from './Modal';

const ROWS = 20;
const ROW_PX = 22;
/** Tallest spacer the scrollbar gets; well inside what WebKit and Chromium lay out. */
const MAX_SPACER_PX = 8_000_000;
const COLUMNS = Array.from({ length: BYTES_PER_ROW }, (_, index) => index);

export function HexDialog() {
  useLanguage();
  const [source, setSource] = useState<HexSource | null>(null);
  const [failure, setFailure] = useState<string | null>(null);

  useEffect(() => {
    let gone = false;
    hexSource().then(
      (resolved) => {
        if (!gone) setSource(resolved);
      },
      (error: unknown) => {
        if (!gone) setFailure(error instanceof Error ? error.message : String(error));
      },
    );
    return () => {
      gone = true;
    };
  }, []);

  return (
    <Modal
      title={source ? t('Hex-Ansicht – {name}', { name: source.name }) : t('Hex-Ansicht')}
      onClose={closeDialog}
      wide
    >
      {source ? (
        <HexGrid source={source} />
      ) : (
        <p className="hexview-message" role="status">
          {failure ?? t('Wird gelesen …')}
        </p>
      )}
    </Modal>
  );
}

function HexGrid({ source }: { source: HexSource }) {
  const id = useId();
  const { size } = source;
  const totalRows = Math.max(1, Math.ceil(size / BYTES_PER_ROW));
  const maxTop = Math.max(0, totalRows - ROWS);
  // A short file gets a short grid rather than a box of empty rows.
  const viewPx = Math.min(ROWS, totalRows) * ROW_PX;
  const spacerPx = Math.min(totalRows * ROW_PX, MAX_SPACER_PX);
  const scrollRange = Math.max(spacerPx - viewPx, 0);

  const [top, setTop] = useState(0);
  const [anchor, setAnchor] = useState(0);
  const [caret, setCaret] = useState(0);
  const [visible, setVisible] = useState<{ offset: number; bytes: Uint8Array } | null>(null);
  const [goto, setGoto] = useState('');
  const [gotoError, setGotoError] = useState<string | null>(null);

  const scroller = useRef<HTMLDivElement>(null);
  /** The scrollTop this component set itself, so its own scroll event is not read back. */
  const setByUs = useRef(-1);
  const dragging = useRef(false);
  const wheelRest = useRef(0);

  const lo = Math.min(anchor, caret);
  const hi = Math.max(anchor, caret);

  // The dialog focused its first control before the bytes arrived; the grid is
  // where the keyboard belongs.
  useEffect(() => {
    scroller.current?.focus();
  }, []);

  // The rows on screen, read whenever the first one changes.
  useEffect(() => {
    let gone = false;
    const offset = top * BYTES_PER_ROW;
    source.read(offset, ROWS * BYTES_PER_ROW).then(
      (bytes) => {
        if (!gone) setVisible({ offset, bytes });
      },
      (error: unknown) => {
        if (!gone) toast('error', error instanceof Error ? error.message : String(error));
      },
    );
    return () => {
      gone = true;
    };
  }, [source, top]);

  // The scrollbar follows the first row, whoever moved it.
  useEffect(() => {
    const element = scroller.current;
    if (!element || maxTop === 0) return;
    const wanted = Math.round((top / maxTop) * scrollRange);
    if (Math.abs(element.scrollTop - wanted) >= 1) {
      setByUs.current = wanted;
      element.scrollTop = wanted;
    }
  }, [top, maxTop, scrollRange]);

  // Not React's onWheel: that listener is passive and cannot stop the native
  // scroll, which on a large file would jump hundreds of rows per notch.
  useEffect(() => {
    const element = scroller.current;
    if (!element) return;
    const onWheel = (event: WheelEvent) => {
      // Sideways is left to the browser: a narrow window scrolls the columns.
      if (Math.abs(event.deltaX) > Math.abs(event.deltaY)) return;
      event.preventDefault();
      const rows =
        event.deltaMode === WheelEvent.DOM_DELTA_LINE
          ? event.deltaY
          : event.deltaMode === WheelEvent.DOM_DELTA_PAGE
            ? event.deltaY * ROWS
            : event.deltaY / ROW_PX;
      wheelRest.current += rows;
      const whole = Math.trunc(wheelRest.current);
      if (whole === 0) return;
      wheelRest.current -= whole;
      setTop((current) => Math.min(Math.max(current + whole, 0), maxTop));
    };
    element.addEventListener('wheel', onWheel, { passive: false });
    return () => element.removeEventListener('wheel', onWheel);
  }, [maxTop]);

  useEffect(() => {
    const stop = () => {
      dragging.current = false;
    };
    window.addEventListener('mouseup', stop);
    return () => window.removeEventListener('mouseup', stop);
  }, []);

  const onScroll = () => {
    const element = scroller.current;
    if (!element || scrollRange === 0) return;
    if (Math.abs(element.scrollTop - setByUs.current) < 1) return;
    setByUs.current = -1;
    setTop(Math.round((element.scrollTop / scrollRange) * maxTop));
  };

  const place = (offset: number, extend: boolean) => {
    setCaret(offset);
    if (!extend) setAnchor(offset);
    setTop((current) => scrollToRow(current, Math.floor(offset / BYTES_PER_ROW), ROWS));
  };

  const copy = async () => {
    const count = hi - lo + 1;
    if (size === 0) return;
    if (count > MAX_COPY_BYTES) {
      toast('info', t('Höchstens 1 MiB auf einmal als Hex kopieren.'));
      return;
    }
    try {
      await navigator.clipboard.writeText(toHexString(await source.read(lo, count)));
      toast('success', t('{count} Bytes als Hex kopiert.', { count }));
    } catch {
      toast('error', t('Die Zwischenablage hat abgelehnt.'));
    }
  };

  const onKeyDown = (event: KeyboardEvent) => {
    const mod = event.ctrlKey || event.metaKey;
    if (mod && event.key.toLowerCase() === 'c') {
      event.preventDefault();
      void copy();
      return;
    }
    if (mod && event.key.toLowerCase() === 'a') {
      event.preventDefault();
      setAnchor(0);
      setCaret(Math.max(size - 1, 0));
      return;
    }
    const next = moveCaret(caret, event.key, mod, size, ROWS);
    if (next === null) return;
    event.preventDefault();
    place(next, event.shiftKey);
  };

  const offsetOf = (event: MouseEvent) => {
    const cell = (event.target as HTMLElement).closest<HTMLElement>('[data-offset]');
    return cell ? Number(cell.dataset.offset) : null;
  };

  const onMouseDown = (event: MouseEvent) => {
    if (event.button !== 0) return;
    const offset = offsetOf(event);
    if (offset === null) return;
    // No native text selection: the grid draws its own, in both columns.
    event.preventDefault();
    scroller.current?.focus();
    dragging.current = true;
    place(offset, event.shiftKey);
  };

  const onMouseOver = (event: MouseEvent) => {
    if (!dragging.current) return;
    const offset = offsetOf(event);
    if (offset !== null) setCaret(offset);
  };

  const jump = () => {
    const offset = parseOffset(goto);
    if (offset === null || offset >= Math.max(size, 1)) {
      setGotoError(
        t('Ein Offset zwischen 0 und {last} eingeben.', {
          last: `0x${formatOffset(Math.max(size - 1, 0), size)}`,
        }),
      );
      return;
    }
    setGotoError(null);
    place(offset, false);
    scroller.current?.focus();
  };

  const cellId = (offset: number) => `${id}-b${offset}`;
  const caretOnScreen =
    visible !== null &&
    caret >= visible.offset &&
    caret < visible.offset + visible.bytes.length &&
    caret >= top * BYTES_PER_ROW;
  const caretByte =
    visible && caret >= visible.offset && caret < visible.offset + visible.bytes.length
      ? visible.bytes[caret - visible.offset]
      : undefined;

  const rows = [];
  for (let row = 0; row < ROWS && top + row < totalRows; row += 1) {
    const rowOffset = (top + row) * BYTES_PER_ROW;
    const byteAt = (column: number) => {
      const offset = rowOffset + column;
      if (!visible || offset >= size) return undefined;
      return visible.bytes[offset - visible.offset];
    };
    const state = (offset: number) =>
      offset === caret ? 'caret' : offset >= lo && offset <= hi ? 'selected' : undefined;
    rows.push(
      <div
        key={rowOffset}
        className="hexview-row"
        role="row"
        aria-rowindex={top + row + 2}
        style={{ height: ROW_PX }}
      >
        <span className="hexview-offset" role="rowheader">
          {formatOffset(rowOffset, size)}
        </span>
        {COLUMNS.map((column) => {
          const offset = rowOffset + column;
          const byte = byteAt(column);
          if (offset >= size) return <span key={column} className="hexview-byte" role="none" />;
          return (
            <span
              key={column}
              id={cellId(offset)}
              className="hexview-byte"
              role="gridcell"
              aria-selected={offset >= lo && offset <= hi}
              data-offset={offset}
              data-state={state(offset)}
            >
              {byte === undefined ? '··' : hexByte(byte)}
            </span>
          );
        })}
        <span className="hexview-ascii" role="gridcell">
          {COLUMNS.map((column) => {
            const offset = rowOffset + column;
            const byte = byteAt(column);
            if (offset >= size) return null;
            return (
              <span key={column} data-offset={offset} data-state={state(offset)}>
                {byte === undefined ? ' ' : asciiChar(byte)}
              </span>
            );
          })}
        </span>
      </div>,
    );
  }

  return (
    <div className="hexview">
      <div className="hexview-toolbar">
        <form
          className="hexview-goto"
          onSubmit={(event) => {
            event.preventDefault();
            jump();
          }}
        >
          <label htmlFor={`${id}-goto`}>{t('Gehe zu Offset')}</label>
          <input
            id={`${id}-goto`}
            type="text"
            value={goto}
            spellCheck={false}
            autoComplete="off"
            placeholder={t('z. B. 0x1F0 oder 496')}
            aria-invalid={gotoError ? true : undefined}
            aria-describedby={gotoError ? `${id}-goto-error` : undefined}
            onChange={(event) => setGoto(event.target.value)}
          />
          <button type="submit">{t('Springen')}</button>
        </form>
        <button type="button" disabled={size === 0} onClick={() => void copy()}>
          {t('Als Hex kopieren')}
        </button>
      </div>
      {gotoError ? (
        <p id={`${id}-goto-error`} className="hexview-error">
          {gotoError}
        </p>
      ) : null}
      {source.note ? <p className="hexview-note">{source.note}</p> : null}

      <div
        ref={scroller}
        className="hexview-scroll"
        role="grid"
        tabIndex={0}
        data-autofocus
        aria-label={t('Bytes')}
        aria-readonly
        aria-multiselectable
        aria-rowcount={totalRows + 1}
        aria-activedescendant={caretOnScreen ? cellId(caret) : undefined}
        style={{ height: viewPx + ROW_PX }}
        onScroll={onScroll}
        onKeyDown={onKeyDown}
        onMouseDown={onMouseDown}
        onMouseOver={onMouseOver}
      >
        <div className="hexview-rows" style={{ height: viewPx + ROW_PX }}>
          <div
            className="hexview-row hexview-head"
            role="row"
            aria-rowindex={1}
            style={{ height: ROW_PX }}
          >
            <span className="hexview-offset" role="columnheader">
              {t('Offset')}
            </span>
            {COLUMNS.map((column) => (
              <span key={column} className="hexview-byte" role="columnheader">
                {hexByte(column)}
              </span>
            ))}
            <span className="hexview-ascii" role="columnheader">
              {t('ASCII')}
            </span>
          </div>
          {size === 0 ? <p className="hexview-message">{t('Die Datei ist leer.')}</p> : rows}
        </div>
        <div aria-hidden="true" style={{ height: scrollRange }} />
      </div>

      <p className="hexview-status">
        {size === 0
          ? t('0 Bytes')
          : t('Offset 0x{offset} ({decimal}) · Wert {value} · {count} von {size} Bytes markiert', {
              offset: formatOffset(caret, size),
              decimal: caret,
              value: caretByte === undefined ? '–' : `0x${hexByte(caretByte)} (${caretByte})`,
              count: hi - lo + 1,
              size,
            })}
      </p>
    </div>
  );
}
