/**
 * A tile moved by its header on the stage, as the page wires it: the press
 * handed to the app's one drag manager, the gesture's owner (`stageGesture`)
 * told when it starts, ends and is called off, and in between the chip that
 * names the tile moved following the pointer — written straight on it, no
 * render asked for it — and the zone the pointer is over aimed at.
 *
 * - Only a tile that may be moved is grabbed (`movable`): none while a
 *   member is maximized, nor on a team of one.
 * - A press is a gesture from `STAGE_DRAG_START_PX` of travel; short of it,
 *   it stays a click — the header's, which selects the tile. The drag holds
 *   the tile moved: the deck taking it off the grid ends it, as everything
 *   else the manager ends a drag for does — Escape, which reaches no
 *   terminal past it, the window lost or resized, a context menu, an item of
 *   the menu, another workspace or team in front.
 * - At most once a frame, the chip is written where the pointer is, and the
 *   pointer looked up on the moved tile's zones once they are pinned
 *   (`moveAim`), in px of the grid's box, under whatever covers the stage
 *   (`dropBlockers`); what is aimed at is the stage's to draw, so it is
 *   rendered only when it changes — another tile, or another zone of it.
 * - Let go, the move is released aimed where the pointer let go — the aim
 *   the preview shows while the release is written — and the tile it moved
 *   asks for the keyboard once that is written (`keyboardAfterMove`); called
 *   off, it is cancelled.
 */
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
  type PointerEvent as ReactPointerEvent,
  type RefCallback,
  type RefObject,
} from "react";
import { dropBlockers } from "./dragDrop";
import { useRuntimePart } from "./runtimeContext";
import { pinnedOn, type PinnedGesture, type PinnedMove } from "./stageGesture";
import { keyboardAfterMove } from "../presentation/stage/afterMove";
import { movable, moveAim, type MoveAim } from "../presentation/stage/dropZones";
import type { StageFrame } from "../presentation/stage/frameKey";
import { placeDragLabel, STAGE_DRAG_START_PX, useDragManager, type DragPoint } from "../ui/dragManager";

/** A tile's move by its header, as the stage holds it. */
export interface HeaderMove {
  /** The header of `paneId`'s tile pressed to grab it. */
  press(event: ReactPointerEvent, paneId: string): void;
  /** Where the move is aimed: a zone of a tile, or none. */
  aim: MoveAim | null;
  /** The chip that follows the pointer while the move lasts — the tile's
   * name — or none. */
  chip: { name: string } | null;
  /** The chip's element, which it is written where the pointer is on. */
  chipRef: RefObject<HTMLDivElement | null>;
  /** The grid's box, which the zones lie in: handed on to the `grid` the
   * hook was given as well. */
  grid: RefCallback<HTMLElement>;
  /** The moved tile's picture while its move pins it on `workspaceId`'s
   * stage; null with none pinned there. */
  pinnedOn(workspaceId: string): PinnedMove | null;
}

/** A press of this stage's: how its session ends quietly, the pointer last
 * heard — none before the gesture starts — the frame asked to write it, and
 * whether it became a gesture. */
interface Press {
  end: () => void;
  point: DragPoint | null;
  frame: number;
  started: boolean;
}

/** `pinned` if it is a move's picture; null for none, or another kind's. */
function moving(pinned: PinnedGesture | null): PinnedMove | null {
  return pinned?.kind === "move" ? pinned : null;
}

/** Whether `a` and `b` aim at one zone: the same tile, the same way — of
 * one move's zones, what it lands is theirs. */
function sameAim(a: MoveAim | null, b: MoveAim | null): boolean {
  return a === b || (a !== null && b !== null && a.target === b.target && a.how === b.how);
}

/** `press` over, the stage's press no more: no frame of it is written
 * after. */
function over(press: Press, pressed: RefObject<Press | null>): void {
  if (press.frame !== 0) cancelAnimationFrame(press.frame);
  press.frame = 0;
  if (pressed.current === press) pressed.current = null;
}

/**
 * The header move of `workspaceId`'s stage, whose open team is framed as
 * `shown` — none at the cards level — its members named by `nameOf`; the
 * grid's box handed on to `grid`.
 */
export function useHeaderMove(
  workspaceId: string,
  shown: StageFrame | null,
  nameOf: (paneId: string) => string,
  grid: RefCallback<HTMLElement>,
): HeaderMove {
  const drags = useDragManager();
  const gesture = useRuntimePart("stageGesture");
  const focus = useRuntimePart("paneInputFocus");
  const pinned = useSyncExternalStore(gesture.subscribe, gesture.getSnapshot);
  const latest = useRef({ workspaceId, shown, nameOf });
  latest.current = { workspaceId, shown, nameOf };
  const box = useRef<HTMLElement | null>(null);
  const chipRef = useRef<HTMLDivElement | null>(null);
  const pressed = useRef<Press | null>(null);
  const [aim, setAim] = useState<MoveAim | null>(null);
  const aimed = useRef<MoveAim | null>(null);
  const [chip, setChip] = useState<{ name: string } | null>(null);

  /** The move aimed at `next`: rendered only if it is another zone. */
  const aimTo = useCallback((next: MoveAim | null) => {
    if (sameAim(aimed.current, next)) return;
    aimed.current = next;
    setAim(next);
  }, []);

  /** Where a pointer at `point` aims, once the move's zones are pinned. */
  const aimAt = useCallback(
    (point: DragPoint): MoveAim | null => {
      const zones = moving(gesture.getSnapshot())?.zones;
      const grid = box.current;
      if (zones === undefined || grid === null) return null;
      const { left, top } = grid.getBoundingClientRect();
      return moveAim(zones, point, { left, top }, dropBlockers());
    },
    [gesture],
  );

  /** The pointer last heard written on the stage: the chip there, and the
   * zone under it aimed at. */
  const paint = useCallback(() => {
    const point = pressed.current?.point ?? null;
    if (point === null) return;
    if (chipRef.current !== null) placeDragLabel(chipRef.current, point);
    aimTo(aimAt(point));
  }, [aimAt, aimTo]);

  const press = useCallback(
    (event: ReactPointerEvent, paneId: string) => {
      const { workspaceId, shown, nameOf } = latest.current;
      if (shown === null || !movable(shown.frame, paneId)) return;
      const asked = { workspaceId, team: shown.ask.team, ask: shown.ask, source: paneId };
      const own: Press = { end: () => {}, point: null, frame: 0, started: false };
      const end = drags.start(event.nativeEvent, {
        source: "move",
        tiles: [paneId],
        startThresholdPx: STAGE_DRAG_START_PX,
        onStart: ({ current }) => {
          own.started = true;
          own.point = current;
          aimTo(null);
          setChip({ name: nameOf(paneId) });
          gesture.startMove(asked);
        },
        onMove: ({ current }) => {
          own.point = current;
          if (own.frame !== 0) return;
          own.frame = requestAnimationFrame(() => {
            own.frame = 0;
            if (pressed.current === own) paint();
          });
        },
        onDrop: ({ current }) => {
          over(own, pressed);
          setChip(null);
          // One aim, where the pointer let go: the one the preview shows
          // while its release is written, and the one released.
          const released = aimAt(current);
          aimTo(released);
          void gesture.releaseMove(released).then((result) => {
            const pane = keyboardAfterMove(result);
            if (pane !== null) focus.requestFocus(pane);
          });
        },
        onCancel: () => {
          over(own, pressed);
          setChip(null);
          aimTo(null);
          gesture.cancel();
        },
      });
      // A press refused leaves the stage's own press, and its end, as they were.
      if (end === null) return;
      own.end = end;
      pressed.current = own;
    },
    [aimAt, aimTo, drags, focus, gesture, paint],
  );

  const gridRef = useCallback(
    (element: HTMLElement | null) => {
      box.current = element;
      grid(element);
    },
    [grid],
  );

  // After every commit: the chip just drawn, and the zones pinned since the
  // last move, are written with the pointer held.
  useLayoutEffect(() => {
    paint();
  });

  // The stage going ends its press quietly, and the gesture with it.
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

  const pinnedHere = useCallback((on: string) => moving(pinnedOn(pinned, on)), [pinned]);

  return { press, aim, chip, chipRef, grid: gridRef, pinnedOn: pinnedHere };
}
