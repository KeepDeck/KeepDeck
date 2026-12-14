/**
 * A press on the stage — a divider's, a corner's, a tile's header — as the
 * drag manager runs it for the gesture it begins, one at a time:
 * - from STAGE_DRAG_START_PX on, its gesture begun;
 * - where the pointer is heard kept as the press's place, and written on
 *   the stage at most once a frame, while it is still the stage's press;
 * - let go, the press over, then its drop; called off, the press over, then
 *   what it undoes and the gesture called off;
 * - the stage going ends its press quietly, and the gesture with it.
 */
import { useCallback, useEffect, useRef, type PointerEvent as ReactPointerEvent } from "react";
import { STAGE_DRAG_START_PX, useDragManager, type PointerDragFrame } from "../ui/dragManager";
import { useRuntimePart } from "./runtimeContext";

/** One press on the stage: how its starter ends it, where it was last
 * heard, the frame its writing waits for, and whether its gesture began. */
interface Held<T> {
  end: () => void;
  at: T | null;
  frame: number;
  started: boolean;
}

/** What a press of `S` hands the drag manager, keeping `T` as its place. */
export interface StagePressDrag<S, T> {
  source: S;
  /** The stage tiles the press holds, by pane id. */
  tiles: readonly string[];
  /** What of a frame the press keeps as its place: its travel, or its point. */
  at: (frame: PointerDragFrame<S>) => T;
  /** The press's place written on the stage. */
  paint: () => void;
  /** The gesture begun. */
  start: () => void;
  /** Let go, at `frame`. */
  drop: (frame: PointerDragFrame<S>) => void;
  /** Called off, before its gesture is. */
  cancel?: () => void;
}

export interface StagePress<T> {
  /** Where the stage's press was last heard: none with no press, or none
   * heard yet. */
  at(): T | null;
  /** `event`'s press handed on as `drag`. */
  begin<S>(event: ReactPointerEvent, drag: StagePressDrag<S, T>): void;
}

/** `press` over, the stage's press no more: no frame of it is written
 * after. */
function over<T>(press: Held<T>, pressed: { current: Held<T> | null }): void {
  if (press.frame !== 0) cancelAnimationFrame(press.frame);
  press.frame = 0;
  if (pressed.current === press) pressed.current = null;
}

/** The stage's one press, kept as `T`. */
export function useStagePress<T>(): StagePress<T> {
  const drags = useDragManager();
  const gesture = useRuntimePart("stageGesture");
  const pressed = useRef<Held<T> | null>(null);

  const at = useCallback(() => pressed.current?.at ?? null, []);

  const begin = useCallback(
    <S>(event: ReactPointerEvent, drag: StagePressDrag<S, T>) => {
      const own: Held<T> = { end: () => {}, at: null, frame: 0, started: false };
      const end = drags.start(event.nativeEvent, {
        source: drag.source,
        tiles: drag.tiles,
        startThresholdPx: STAGE_DRAG_START_PX,
        onStart: (frame) => {
          own.started = true;
          own.at = drag.at(frame);
          drag.start();
        },
        onMove: (frame) => {
          own.at = drag.at(frame);
          if (own.frame !== 0) return;
          // A press over cancels the frame it asked (`over`).
          own.frame = requestAnimationFrame(() => {
            own.frame = 0;
            drag.paint();
          });
        },
        onDrop: (frame) => {
          over(own, pressed);
          drag.drop(frame);
        },
        onCancel: () => {
          over(own, pressed);
          drag.cancel?.();
          gesture.cancel();
        },
      });
      // A press refused leaves the stage's own press, and its end, as they were.
      if (end === null) return;
      own.end = end;
      pressed.current = own;
    },
    [drags, gesture],
  );

  useEffect(
    () => () => {
      const own = pressed.current;
      if (own === null) return;
      over(own, pressed);
      own.end();
      if (own.started) gesture.cancel();
    },
    [gesture],
  );

  return { at, begin };
}
