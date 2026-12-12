import { beforeEach, describe, expect, it } from 'vitest';
import {
  compareWithText,
  getCompare,
  isCompareReference,
  nextDifferenceIndex,
  stopCompare,
} from './compare';
import { getMeta, openDoc } from './documents';
import { paneIds } from './layout';
import { getWorkspace, paneOf, resetWorkspace, showDoc } from './workspace';

describe('walking the differences', () => {
  const lines = [3, 10, 20];

  it('goes to the next block below the caret, and wraps to the first', () => {
    expect(nextDifferenceIndex(lines, 1, false)).toBe(0);
    expect(nextDifferenceIndex(lines, 3, false)).toBe(1);
    expect(nextDifferenceIndex(lines, 15, false)).toBe(2);
    expect(nextDifferenceIndex(lines, 20, false)).toBe(0);
  });

  it('goes to the previous block above the caret, and wraps to the last', () => {
    expect(nextDifferenceIndex(lines, 15, true)).toBe(1);
    expect(nextDifferenceIndex(lines, 10, true)).toBe(0);
    expect(nextDifferenceIndex(lines, 3, true)).toBe(2);
  });
});

describe('comparing with a text that is not open', () => {
  beforeEach(() => {
    stopCompare();
    resetWorkspace();
  });

  it('puts the reference on the left, the tab on the right, and closes the reference after', () => {
    const doc = openDoc({ path: '/notes/a.txt', name: 'a.txt', text: 'new\n' });
    showDoc(doc);

    compareWithText(doc, 'old\n', 'a.txt (gespeichert)');

    const [left, right] = paneIds(getWorkspace().layout);
    const reference = getWorkspace().panes[left!]!.active!;
    expect(getMeta(reference)?.name).toBe('a.txt (gespeichert)');
    expect(getMeta(reference)?.dirty).toBe(false);
    expect(paneOf(doc)).toBe(right);
    expect(getCompare()).toMatchObject({ active: true, left, right });
    expect(isCompareReference(reference)).toBe(true);
    expect(isCompareReference(doc)).toBe(false);

    stopCompare();
    expect(getMeta(reference)).toBeUndefined();
    expect(isCompareReference(reference)).toBe(false);
    expect(getMeta(doc)).toBeDefined();
  });
});
