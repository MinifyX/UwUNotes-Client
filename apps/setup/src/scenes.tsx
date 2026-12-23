/**
 * The pictures of Nyu the setup shows, one per thing that can be happening.
 *
 * The painted poses from @uwusuite/design (docs/nyu.md there). `main.tsx`
 * loads them from `/nyu/`, which the release build fills from the private Nyu
 * repo; a build without them simply shows no Nyu. Everything here is
 * decorative (`alt=""`): the sentence beside the picture is the message.
 *
 * A failure has no picture at all: the suite shows Nyu for light moments, never
 * for real errors. A user whose disk is full is not the audience for a cat.
 */

import { Nyu, NyuScene } from '@uwusuite/design';

/** Waiting to be told to go: Nyu with UwUNotes' notepad. */
export const WaitingScene = () => <NyuScene name="welcome" className="setup-scene" />;

/** Working: Nyu waits and floats while the files go in. */
export const WorkingScene = () => <Nyu pose="wartet" motion="bob" className="setup-scene" />;

/** Installed: Nyu is pleased about it. */
export const DoneScene = () => (
  <div className="setup-pop">
    <NyuScene name="done" className="setup-scene" />
  </div>
);

/** About to be removed: Nyu not sure what to make of it. */
export const UninstallScene = () => <NyuScene name="puzzled" className="setup-scene" />;

/** Removed. One wave on the way out. */
export const GoodbyeScene = () => <NyuScene name="goodbye" className="setup-scene" />;
