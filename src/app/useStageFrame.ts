import { useCallback, useMemo, useSyncExternalStore } from "react";
import type { Workspace, WorkspaceView } from "../domain/deck";
import type { StageFrame } from "../presentation/stage/frameKey";
import { stageShows } from "../presentation/stage/stageShows";
import { useRuntimePart } from "./runtimeContext";
import type { StageFrames } from "./stageFrames";

/** The stage's frames as the app reads them. */
export interface StageFrameRead {
  /** Whether the stage shows (stageShows): from the moment the deck was
   *  ready with every workspace on the stage's frame in, for the rest of the
   *  page's life. */
  shows: boolean;
  /** The frame `ws`'s open team is laid in, as `view` shows it, if it is
   *  in; null at the cards level too. */
  of(ws: Workspace, view: WorkspaceView | undefined): StageFrame | null;
}

/** A read of `frames` for useSyncExternalStore: a new one on each change of
 *  the frames held, so the stage reads them again, and one that shows once
 *  the stage shows. */
function readerOf(frames: StageFrames) {
  let changes = 0;
  let shows = false;
  let last: { changes: number; read: StageFrameRead } | null = null;
  return {
    subscribe: (listener: () => void) =>
      frames.subscribe(() => {
        changes += 1;
        listener();
      }),
    read: (ready: boolean): StageFrameRead => {
      shows = stageShows(shows, ready, frames.filled());
      if (last === null || last.changes !== changes || last.read.shows !== shows) {
        last = { changes, read: { shows, of: (ws, view) => frames.of(ws, view) } };
      }
      return last.read;
    },
  };
}

/**
 * The stage's frames, from the runtime's data owner of them: whether the
 * stage shows on the deck `ready` says is loaded or not, and each
 * workspace's frame — read again on each change.
 */
export function useStageFrame(ready: boolean): StageFrameRead {
  const frames = useRuntimePart("stageFrames");
  const reader = useMemo(() => readerOf(frames), [frames]);
  const read = useCallback(() => reader.read(ready), [reader, ready]);
  return useSyncExternalStore(reader.subscribe, read);
}
