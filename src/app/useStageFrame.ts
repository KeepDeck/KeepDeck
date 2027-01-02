import { useCallback, useMemo, useSyncExternalStore } from "react";
import type { Project, ProjectView } from "../domain/deck";
import type { StageFrame } from "../presentation/stage/frameKey";
import { stageShows } from "../presentation/stage/stageShows";
import { useRuntimePart } from "./runtimeContext";
import type { StageFrames } from "./stageFrames";
import { shownFrame, type PinnedGesture, type StageGesture } from "./stageGesture";

/** The stage's frames as the app reads them. */
export interface StageFrameRead {
  /** Whether the stage shows (stageShows): from the moment the deck was
   *  ready with every project on the stage's frame in, for the rest of the
   *  page's life. */
  shows: boolean;
  /** The frame `project`'s open team is laid in, as `view` shows it, if it is
   *  in — the press's picture while a divider's gesture is pinned there
   *  (`shownFrame`); null at the cards level too. */
  of(project: Project, view: ProjectView | undefined): StageFrame | null;
}

/** A read of `frames` and `gesture` for useSyncExternalStore: a new one on
 *  each change of the frames held and of the picture the gesture pins, so
 *  the stage reads them again, and one that shows once the stage shows. */
function readerOf(frames: StageFrames, gesture: StageGesture) {
  let changes = 0;
  let shows = false;
  let last: { changes: number; pinned: PinnedGesture | null; read: StageFrameRead } | null = null;
  return {
    subscribe: (listener: () => void) => {
      const stops = [
        frames.subscribe(() => {
          changes += 1;
          listener();
        }),
        gesture.subscribe(listener),
      ];
      return () => {
        for (const stop of stops) stop();
      };
    },
    read: (ready: boolean): StageFrameRead => {
      shows = stageShows(shows, ready, frames.filled());
      const pinned = gesture.getSnapshot();
      if (last === null || last.changes !== changes || last.pinned !== pinned || last.read.shows !== shows) {
        last = { changes, pinned, read: { shows, of: (project, view) => shownFrame(frames, gesture, project, view) } };
      }
      return last.read;
    },
  };
}

/**
 * The stage's frames, from the runtime's data owner of them and the owner
 * of a divider's gesture: whether the stage shows on the deck `ready` says
 * is loaded or not, and each project's frame — read again on each change.
 */
export function useStageFrame(ready: boolean): StageFrameRead {
  const frames = useRuntimePart("stageFrames");
  const gesture = useRuntimePart("stageGesture");
  const reader = useMemo(() => readerOf(frames, gesture), [frames, gesture]);
  const read = useCallback(() => reader.read(ready), [reader, ready]);
  return useSyncExternalStore(reader.subscribe, read);
}
