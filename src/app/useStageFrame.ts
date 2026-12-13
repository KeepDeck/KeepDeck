import { useMemo, useSyncExternalStore } from "react";
import type { Workspace, WorkspaceView } from "../domain/deck";
import type { StageFrame } from "../presentation/stage/frameKey";
import { useRuntimePart } from "./runtimeContext";
import type { StageFrames } from "./stageFrames";

/** The stage's frames as the app reads them. */
export interface StageFrameRead {
  /** Whether the stage's frames were filled — every workspace on the stage
   *  had its frame in — at some point of the page's life: the stage shows
   *  from then on, and stays. A workspace whose frame is not in after that
   *  draws its tiles hidden; the stage is not taken down for it, which
   *  would tear down every terminal on it. */
  filled: boolean;
  /** The frame `ws`'s open team is laid in, as `view` shows it, if it is
   *  in; null at the cards level too. */
  of(ws: Workspace, view: WorkspaceView | undefined): StageFrame | null;
}

/** A read of `frames` for useSyncExternalStore: a new one on each change of
 *  the frames held, so the stage reads them again, and filled once filled. */
function readerOf(frames: StageFrames) {
  let changes = 0;
  let filled = false;
  let last: { changes: number; read: StageFrameRead } | null = null;
  return {
    subscribe: (listener: () => void) =>
      frames.subscribe(() => {
        changes += 1;
        listener();
      }),
    read: (): StageFrameRead => {
      filled ||= frames.filled();
      if (last === null || last.changes !== changes || last.read.filled !== filled) {
        last = { changes, read: { filled, of: (ws, view) => frames.of(ws, view) } };
      }
      return last.read;
    },
  };
}

/**
 * The stage's frames, from the runtime's data owner of them: whether the
 * stage may show, and each workspace's frame — read again on each change.
 */
export function useStageFrame(): StageFrameRead {
  const frames = useRuntimePart("stageFrames");
  const reader = useMemo(() => readerOf(frames), [frames]);
  return useSyncExternalStore(reader.subscribe, reader.read);
}
