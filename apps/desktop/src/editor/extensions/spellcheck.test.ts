/**
 * The editor half of the spell checker, with a fake worker: words go out in
 * one batch, wrong ones come back underlined, and the menu's choices act on
 * the right word.
 */

import { history, undo } from '@codemirror/commands';
import { EditorState } from '@codemirror/state';
import { EditorView } from '@codemirror/view';
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { registerView } from '../../lib/views';
import { getWorkspace } from '../../lib/workspace';
import { pluginById } from './registry';
import type { SpellRequest } from './spell.worker';
import { addToDictionary, ignoreWord, registerSpellcheck, spellMenu } from './spellcheck';

const WRONG = new Set(['Tset', 'Fehlerr', 'Wrod']);
const requests: SpellRequest[] = [];

class FakeWorker {
  onmessage: ((event: { data: unknown }) => void) | null = null;
  onerror: (() => void) | null = null;
  postMessage(request: SpellRequest) {
    requests.push(request);
    const words =
      'suggest' in request ? ['Test', 'Tests'] : request.check.filter((w) => WRONG.has(w));
    queueMicrotask(() => this.onmessage?.({ data: { id: request.id, words } }));
  }
  terminate() {}
}

beforeAll(() => {
  vi.stubGlobal('Worker', FakeWorker);
  // jsdom has no layout; the menu only needs some coordinates.
  Range.prototype.getClientRects = () => [] as unknown as DOMRectList;
  Range.prototype.getBoundingClientRect = () => new DOMRect();
  registerSpellcheck();
});

const cleanup: (() => void)[] = [];
afterEach(() => {
  for (const done of cleanup.splice(0)) done();
  vi.useRealTimers();
});

function viewOf(doc: string): EditorView {
  const view = new EditorView({
    state: EditorState.create({
      doc,
      extensions: [history(), pluginById('spellcheck')!.build!()],
    }),
    parent: document.body,
  });
  const unregister = registerView(getWorkspace().activePane, view);
  cleanup.push(() => {
    unregister();
    view.destroy();
  });
  return view;
}

const marked = (view: EditorView) =>
  [...view.contentDOM.querySelectorAll('.cm-uwuSpell')].map((el) => el.textContent);

async function settle() {
  await vi.advanceTimersByTimeAsync(250);
}

const command = (id: string) =>
  pluginById('spellcheck')!
    .commands!.find((c) => c.id === id)!
    .run();

describe('spell check in the editor', () => {
  it('asks once per batch and underlines what comes back wrong', async () => {
    vi.useFakeTimers();
    requests.length = 0;
    const view = viewOf('Ein Tset mit Fehlerr hier');
    expect(marked(view)).toEqual([]);
    await settle();
    expect(requests).toHaveLength(1);
    expect(marked(view)).toEqual(['Tset', 'Fehlerr']);

    // Known verdicts are not asked again.
    view.dispatch({ changes: { from: view.state.doc.length, insert: ' Tset' } });
    await settle();
    expect(requests).toHaveLength(1);
  });

  it('leaves the word being typed alone until the caret moves on', async () => {
    vi.useFakeTimers();
    const view = viewOf('Hallo Wrod');
    view.dispatch({ selection: { anchor: view.state.doc.length } });
    await settle();
    expect(marked(view)).toEqual([]);
    view.dispatch({ selection: { anchor: 0 } });
    await settle();
    expect(marked(view)).toEqual(['Wrod']);
  });

  it('replaces from the menu in one undoable step', async () => {
    vi.useFakeTimers();
    const view = viewOf('Ein Tset');
    await settle();
    view.dispatch({ selection: { anchor: 5 } });
    command('spellcheck.suggest');
    await settle();
    const menu = spellMenu()!;
    expect(menu.word).toBe('Tset');
    expect(menu.suggestions).toEqual(['Test', 'Tests']);
    menu.replace('Test');
    menu.close();
    expect(spellMenu()).toBeNull();
    expect(view.state.doc.toString()).toBe('Ein Test');
    undo(view);
    expect(view.state.doc.toString()).toBe('Ein Tset');
  });

  it('drops the mark for added and ignored words', async () => {
    vi.useFakeTimers();
    const view = viewOf('Tset und Fehlerr');
    await settle();
    expect(marked(view)).toEqual(['Tset', 'Fehlerr']);
    addToDictionary('Tset');
    ignoreWord('Fehlerr');
    expect(marked(view)).toEqual([]);
    expect(JSON.parse(window.localStorage.getItem('uwunotes.spellcheck.words')!)).toContain('Tset');
  });

  it('switches off for one tab only', async () => {
    vi.useFakeTimers();
    const view = viewOf('Wrod');
    await settle();
    expect(marked(view)).toEqual(['Wrod']);
    command('spellcheck.toggle-tab');
    expect(marked(view)).toEqual([]);
    command('spellcheck.toggle-tab');
    expect(marked(view)).toEqual(['Wrod']);
  });
});
