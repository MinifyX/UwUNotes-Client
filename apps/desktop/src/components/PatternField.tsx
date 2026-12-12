/**
 * The find bar's text field in Einfach mode: one line of text in which every
 * `{Zahl}`, `{IP}` or `{1}` is drawn as a chip.
 *
 * A small CodeMirror rather than an `<input>`, because an input cannot draw a
 * chip, and a row of inputs with chips between them breaks copy, paste, undo
 * and the caret. Here the field holds the plain text form (see
 * `lib/simple-pattern.ts`); the chips are decorations, atomic so the caret
 * steps over a block in one go and Backspace takes the whole block.
 *
 * Typing `{` lists the blocks. Enter and Shift+Enter go to `onEnter`.
 */

import { forwardRef, useEffect, useImperativeHandle, useRef } from 'react';
import {
  autocompletion,
  closeCompletion,
  completionStatus,
  type Completion,
  type CompletionContext,
} from '@codemirror/autocomplete';
import { history, historyKeymap, defaultKeymap } from '@codemirror/commands';
import { EditorSelection, EditorState, RangeSetBuilder } from '@codemirror/state';
import {
  Decoration,
  EditorView,
  keymap,
  placeholder,
  ViewPlugin,
  WidgetType,
  type DecorationSet,
  type ViewUpdate,
} from '@codemirror/view';
import { uwuChrome } from '../editor/theme';
import { t } from '../lib/i18n';
import {
  BLOCKS,
  blockSpec,
  capturingBlocks,
  parseReplacement,
  parseSimple,
  type BlockPiece,
} from '../lib/simple-pattern';

export type PatternFieldHandle = {
  focus(select?: boolean): void;
  /** Types `text` at the caret, replacing the selection. */
  insert(text: string): void;
  /** Replaces one range, for the chip options. */
  replaceRange(from: number, to: number, text: string): void;
};

type Props = {
  value: string;
  onChange: (value: string) => void;
  onEnter: (shift: boolean) => void;
  /** `find` draws blocks, `replace` draws `{1}`, `{Nr}` … against `pattern`. */
  kind: 'find' | 'replace';
  /** The find pattern, so the replace field knows what `{1}` is. */
  pattern?: string;
  label: string;
  describedBy?: string;
  invalid?: boolean;
  placeholderText?: string;
  onChipClick?: (piece: BlockPiece) => void;
};

type Chip = {
  from: number;
  to: number;
  label: string;
  number: number;
  title: string;
  ref: boolean;
};

function chipsFor(kind: 'find' | 'replace', text: string, pattern: string): Chip[] {
  if (kind === 'find') {
    return parseSimple(text)
      .filter((piece): piece is BlockPiece => piece.kind === 'block')
      .map((piece) => {
        let label = t(blockSpec(piece.block).label);
        if (piece.arg) label += `: ${piece.arg.replace(/\|/g, ', ')}`;
        if (piece.optional) label += '?';
        return {
          from: piece.from,
          to: piece.to,
          label,
          number: piece.group,
          title: t(blockSpec(piece.block).hint),
          ref: false,
        };
      });
  }
  const blocks = capturingBlocks(pattern);
  const groups = blocks.length;
  const chips: Chip[] = [];
  for (const piece of parseReplacement(text, groups)) {
    if (piece.kind === 'ref') {
      const block = blocks[piece.group - 1];
      const name =
        piece.group === 0 ? t('Ganzer Treffer') : block ? t(blockSpec(block.block).label) : '';
      const math = piece.add ? ` ${piece.add > 0 ? '+' : '−'} ${Math.abs(piece.add)}` : '';
      chips.push({
        ...piece,
        label: `${name}${math}`,
        number: piece.group,
        title: name,
        ref: true,
      });
    } else if (piece.kind === 'counter') {
      const label = piece.start === 1 ? t('Nr.') : t('Nr. ab {start}', { start: piece.start });
      chips.push({ ...piece, label, number: 0, title: t('Zählt hoch: 1, 2, 3 …'), ref: true });
    }
  }
  for (const found of text.matchAll(/\{\s*(Zeilenumbruch|Umbruch|line break|Tab)\s*\}/gi)) {
    const name = /tab/i.test(found[1]!) ? t('Tab') : t('Neue Zeile');
    const from = found.index!;
    chips.push({
      from,
      to: from + found[0].length,
      label: name,
      number: 0,
      title: name,
      ref: true,
    });
  }
  chips.sort((a, b) => a.from - b.from);
  return chips;
}

class ChipWidget extends WidgetType {
  constructor(readonly chip: Chip) {
    super();
  }
  eq(other: ChipWidget) {
    const a = this.chip;
    const b = other.chip;
    return a.label === b.label && a.number === b.number && a.ref === b.ref && a.title === b.title;
  }
  toDOM() {
    const span = document.createElement('span');
    span.className = this.chip.ref ? 'pattern-chip pattern-chip-ref' : 'pattern-chip';
    span.title = this.chip.title;
    span.dataset.from = String(this.chip.from);
    if (this.chip.number > 0) {
      const badge = document.createElement('b');
      badge.textContent = String(this.chip.number);
      span.append(badge);
    }
    span.append(this.chip.label);
    return span;
  }
  ignoreEvent() {
    return false;
  }
}

function completions(kind: 'find' | 'replace', pattern: () => string) {
  return (context: CompletionContext) => {
    const before = context.matchBefore(/\{[\p{L}\d +-]*$/u);
    if (!before) return null;
    let options: Completion[];
    if (kind === 'find') {
      options = BLOCKS.map((spec) => ({
        label: `{${spec.id}}`,
        displayLabel: t(spec.label),
        detail: t(spec.hint),
        apply: spec.id === 'Eins von' ? '{Eins von:}' : `{${spec.id}}`,
      }));
    } else {
      options = [
        ...capturingBlocks(pattern()).map((piece) => ({
          label: `{${piece.group}}`,
          displayLabel: `${piece.group} · ${t(blockSpec(piece.block).label)}`,
          detail: t('wieder einsetzen'),
        })),
        { label: '{Nr}', displayLabel: t('Nr.'), detail: t('zählt 1, 2, 3 …') },
        { label: '{Zeilenumbruch}', displayLabel: t('Neue Zeile'), detail: '' },
      ];
    }
    return { from: before.from, options, filter: true };
  };
}

export const PatternField = forwardRef<PatternFieldHandle, Props>(
  function PatternField(props, ref) {
    const host = useRef<HTMLDivElement>(null);
    const view = useRef<EditorView | null>(null);
    // The view is built once; these keep its callbacks reading the latest props.
    const latest = useRef(props);
    latest.current = props;

    useEffect(() => {
      const parent = host.current;
      if (!parent) return;
      const decorations = ViewPlugin.fromClass(
        class {
          decorations: DecorationSet;
          constructor(v: EditorView) {
            this.decorations = this.build(v);
          }
          update(update: ViewUpdate) {
            this.decorations = this.build(update.view);
          }
          build(v: EditorView) {
            const builder = new RangeSetBuilder<Decoration>();
            const text = v.state.doc.toString();
            for (const chip of chipsFor(latest.current.kind, text, latest.current.pattern ?? '')) {
              builder.add(chip.from, chip.to, Decoration.replace({ widget: new ChipWidget(chip) }));
            }
            return builder.finish();
          }
        },
        {
          decorations: (plugin) => plugin.decorations,
          provide: (plugin) =>
            EditorView.atomicRanges.of((v) => v.plugin(plugin)?.decorations ?? Decoration.none),
        },
      );

      const created = new EditorView({
        parent,
        state: EditorState.create({
          doc: latest.current.value,
          extensions: [
            // The editor's colours, for the suggestion list above all.
            uwuChrome,
            history(),
            // One line: a pasted line break becomes the block for it.
            EditorState.transactionFilter.of((tr) => {
              if (!tr.docChanged || tr.newDoc.lines === 1) return tr;
              const flat = tr.newDoc.toString().replace(/\r?\n/g, '{Zeilenumbruch}');
              return [
                tr,
                {
                  changes: { from: 0, to: tr.newDoc.length, insert: flat },
                  selection: EditorSelection.cursor(flat.length),
                  sequential: true,
                },
              ];
            }),
            keymap.of([
              {
                key: 'Enter',
                run: (v) => {
                  if (completionStatus(v.state) === 'active') return false;
                  latest.current.onEnter(false);
                  return true;
                },
                shift: () => {
                  latest.current.onEnter(true);
                  return true;
                },
              },
              {
                key: 'Escape',
                run: (v) => {
                  if (completionStatus(v.state) !== 'active') return false;
                  closeCompletion(v);
                  return true;
                },
              },
            ]),
            autocompletion({
              override: [completions(latest.current.kind, () => latest.current.pattern ?? '')],
              icons: false,
            }),
            keymap.of([...historyKeymap, ...defaultKeymap]),
            placeholder(latest.current.placeholderText ?? ''),
            EditorView.contentAttributes.of({
              'aria-label': latest.current.label,
              'aria-multiline': 'false',
              role: 'textbox',
              spellcheck: 'false',
            }),
            decorations,
            EditorView.updateListener.of((update) => {
              if (update.docChanged) latest.current.onChange(update.state.doc.toString());
            }),
            EditorView.domEventHandlers({
              mousedown: (event, v) => {
                const chip = (event.target as HTMLElement).closest<HTMLElement>('.pattern-chip');
                if (!chip || latest.current.kind !== 'find' || !latest.current.onChipClick)
                  return false;
                const from = Number(chip.dataset.from);
                const piece = parseSimple(v.state.doc.toString()).find(
                  (p): p is BlockPiece => p.kind === 'block' && p.from === from,
                );
                if (!piece) return false;
                event.preventDefault();
                latest.current.onChipClick(piece);
                return true;
              },
            }),
          ],
        }),
      });
      view.current = created;
      return () => {
        created.destroy();
        view.current = null;
      };
    }, []);

    // The value changes from outside too: a template, history, the mode switch.
    useEffect(() => {
      const v = view.current;
      if (!v) return;
      const now = v.state.doc.toString();
      if (now !== props.value) {
        v.dispatch({
          changes: { from: 0, to: now.length, insert: props.value },
          selection: EditorSelection.cursor(props.value.length),
        });
      }
    }, [props.value]);

    // The replace field's chips depend on the find pattern; redraw when it moves.
    useEffect(() => {
      view.current?.dispatch({});
    }, [props.pattern]);

    useEffect(() => {
      const content = view.current?.contentDOM;
      if (!content) return;
      if (props.describedBy) content.setAttribute('aria-describedby', props.describedBy);
      else content.removeAttribute('aria-describedby');
      if (props.invalid) content.setAttribute('aria-invalid', 'true');
      else content.removeAttribute('aria-invalid');
    }, [props.describedBy, props.invalid]);

    useImperativeHandle(ref, () => ({
      focus(select = false) {
        const v = view.current;
        if (!v) return;
        v.focus();
        if (select) v.dispatch({ selection: EditorSelection.range(0, v.state.doc.length) });
      },
      insert(text) {
        const v = view.current;
        if (!v) return;
        v.dispatch(v.state.replaceSelection(text));
        v.focus();
      },
      replaceRange(from, to, text) {
        const v = view.current;
        if (!v) return;
        v.dispatch({ changes: { from, to, insert: text } });
      },
    }));

    return (
      <div
        ref={host}
        className={props.invalid ? 'pattern-field pattern-field-invalid' : 'pattern-field'}
      />
    );
  },
);
