import { describe, expect, it, vi } from 'vitest';

describe('find all from the find bar', () => {
  it('lists hits in the current file or in every open file', async () => {
    vi.resetModules();
    window.localStorage.clear();
    const { openDoc } = await import('./documents');
    const { showDocNext, resetWorkspace } = await import('./workspace');
    const find = await import('./find');
    const search = await import('./project-search');

    resetWorkspace();
    const other = openDoc({ path: null, name: 'Neu 1', text: 'error here\nall fine' });
    showDocNext(other);
    const mine = openDoc({ path: null, name: 'Neu 2', text: 'ok\nerror one\nERROR two' });
    showDocNext(mine);

    find.openFind();
    find.updateFind({ query: 'error' });

    search.findAllFromBar('current');
    let state = search.getProjectSearch();
    expect(state.open).toBe(true);
    expect(state.results.map((r) => r.name)).toEqual(['Neu 2']);
    expect(state.results[0]?.matches.map((m) => m.line)).toEqual([2, 3]);

    search.findAllFromBar('open');
    state = search.getProjectSearch();
    expect(state.matches).toBe(3);
    expect(state.results).toHaveLength(2);
    find.closeFind();
  });
});
