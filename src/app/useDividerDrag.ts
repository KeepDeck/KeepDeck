/**
 * A divider's drag on the stage, and a corner's, as the page wires them:
 * the press handed to the app's one drag manager, the gesture's owner
 * (`stageGesture`) told when it starts, ends and is called off, and in
 * between what moves written straight on the stage — no render asked for
 * it.
 *
 * - A press is a gesture from `STAGE_DRAG_START_PX` of travel; short of it,
 *   it stays a click. A divider's drag holds the two members the divider
 *   stands between; a corner's, those of the first divider of each axis
 *   that meets there, each once: the deck taking any off the grid ends it,
 *   as everything else the manager ends a drag for does — Escape, the
 *   window lost or resized, a context menu, an item of the menu, another
 *   workspace or team in front.
 * - Its travel is the cursor's from the press, across and down. At most
 *   once a frame, while the press's picture is pinned, the point the
 *   gesture stands at is written as one custom property of the grid's box
 *   for each of its lines — a divider's travel along its axis on its track
 *   (`trackPoint`), one line; a corner's on its two (`cornerPoint`), one
 *   line for each boundary (`gestureLine`), which everything the gesture
 *   moves rides — and the labels of the tiles whose words changed
 *   (`gestureView`, `cornerView`) get their text and their dimming. Before
 *   the picture is in, the travel is kept and written once it is.
 * - The gesture's lines are among the grid's box's own lines, which React
 *   writes from the picture and writes again only where their values
 *   change. As the picture goes, before React lays what follows, each line
 *   is handed back as React wrote it: else a frame that lays a line of its
 *   own where the gesture's stood, at the press's value, would keep the
 *   travel there.
 * - Let go, the travel goes to the gesture's release — a divider's along
 *   its axis, a corner's both ways; called off, the gesture is cancelled;
 *   ⌥ at the press moves the divider, or the corner's boundaries, alone.
 * - A double-click asks the divider's split equal, ⌥ its own segment only;
 *   on a corner, the splits of both its boundaries, ⌥ its own segments
 *   only.
 */
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useSyncExternalStore,
  type MouseEvent as ReactMouseEvent,
  type PointerEvent as ReactPointerEvent,
  type RefCallback,
  type RefObject,
} from "react";
import type { Corner } from "../ipc/generated/arrangement/Corner";
import type { Divider } from "../ipc/generated/arrangement/Divider";
import type { Frame } from "../ipc/generated/arrangement/Frame";
import type { FrameAsk } from "../ipc/generated/arrangement/FrameAsk";
import { cornerMembers, cornerNearest, gestureLine, lineAxis, type LineProperty } from "../presentation/stage/stageCss";
import { cornerPoint, cornerView, gestureView, trackPoint, type GestureTile, type Travel } from "../presentation/stage/trackPoint";
import { STAGE_DRAG_START_PX, useDragManager } from "../ui/dragManager";
import { useRuntimePart } from "./runtimeContext";
import { pinnedOn, type CornerGestureAsk, type GestureAsk, type PinnedGesture, type PinnedTrack } from "./stageGesture";

/** A divider's drag, and a corner's, as the stage holds them. */
export interface DividerDrag {
  /** A divider's handle pressed. */
  press(event: ReactPointerEvent, divider: Divider): void;
  /** A divider's handle double-clicked. */
  equalize(event: ReactMouseEvent, divider: Divider): void;
  /** `corner`'s handle pressed, of `frame`'s corners: the press belongs to
   * the corner whose handle's centre is nearest it (`cornerNearest`) —
   * `corner` unless the press lies where another's square meets its own. */
  pressCorner(event: ReactPointerEvent, frame: Frame, corner: Corner): void;
  /** `corner`'s handle double-clicked, of `frame`'s corners: the corner
   * nearest it, as a press. */
  equalizeCorner(event: ReactMouseEvent, frame: Frame, corner: Corner): void;
  /** The grid's box, which the gesture's line is written on. */
  grid: RefCallback<HTMLElement>;
  /** Each tile's label of the gesture's layer, by its pane, as it mounts;
   * null as it goes. */
  label(pane: string, element: HTMLElement | null): void;
  /** The press's picture while a divider's or a corner's gesture pins it
   * on `workspaceId`'s stage; null with none pinned there. */
  pinnedOn(workspaceId: string): PinnedTrack | null;
}

/** A press of this stage's: how its session ends quietly, the travel last
 * heard, across and down — none before the first move — the frame asked
 * to write it, and whether it became a gesture. */
interface Press {
  end: () => void;
  travel: Travel | null;
  frame: number;
  started: boolean;
}

/** What a label was last written: its text and its dimming. */
interface Written {
  text: string;
  dim: boolean;
}

/** The gesture's lines written over the grid's own: on `grid`, while
 * `shown` is pinned — and `lines`, each property as React wrote it
 * there. */
interface Overwritten {
  grid: HTMLElement;
  shown: PinnedTrack;
  lines: LineProperty[];
}

/** The cursor at the press. */
const AT_PRESS: Travel = { x: 0, y: 0 };

/** `pinned` if it is the picture of a press that rides tracks — a
 * divider's or a corner's, which this drag writes over; null for none, or
 * for a move's. */
function tracked(pinned: PinnedGesture | null): PinnedTrack | null {
  return pinned === null || pinned.kind === "move" ? null : pinned;
}

/** What the press's picture `shown` writes with the cursor `travel` from
 * the press: the property of each of its gesture's lines — a divider's
 * one, at its travel along its axis on its track; a corner's two, the
 * vertical boundary's, then the horizontal one's, each at its travel on
 * its own — and what each tile says there, a pane named by `nameOf`. */
function drawn(shown: PinnedTrack, travel: Travel, nameOf: (paneId: string) => string | null): { lines: LineProperty[]; tiles: GestureTile[] } {
  switch (shown.kind) {
    case "divider": {
      const point = trackPoint(shown.track, travel[lineAxis(shown.track.axis)]);
      return { lines: [gestureLine(shown.frame, shown.track, point.by)], tiles: gestureView(shown.track, point, shown.after, nameOf) };
    }
    case "corner": {
      const { corner } = shown;
      const point = cornerPoint(corner, travel);
      return {
        lines: [gestureLine(shown.frame, corner.across, point.across.by), gestureLine(shown.frame, corner.down, point.down.by)],
        tiles: cornerView(corner, point, shown.frame, shown.after, nameOf),
      };
    }
  }
}

/** What `divider` pressed or double-clicked asks of the gesture's owner on
 * `workspaceId`'s stage, its open team framed as `ask` — nothing at the
 * cards level, none framed — ⌥ held moving it alone. */
function gestureAsk({ workspaceId, ask }: { workspaceId: string; ask: FrameAsk | null }, divider: Divider, alt: boolean): GestureAsk | null {
  return ask === null ? null : { workspaceId, team: ask.team, ask, between: divider.between, alone: alt };
}

/** What `corner` pressed or double-clicked asks of the gesture's owner on
 * `workspaceId`'s stage, its open team framed as `ask` — nothing at the
 * cards level, none framed — ⌥ held moving its boundaries alone. */
function cornerGestureAsk({ workspaceId, ask }: { workspaceId: string; ask: FrameAsk | null }, corner: Corner, alt: boolean): CornerGestureAsk | null {
  return ask === null ? null : { workspaceId, team: ask.team, ask, corner, alone: alt };
}

/** `press` over, the stage's press no more: no frame of it is written
 * after. */
function over(press: Press, pressed: RefObject<Press | null>): void {
  if (press.frame !== 0) cancelAnimationFrame(press.frame);
  press.frame = 0;
  if (pressed.current === press) pressed.current = null;
}

/**
 * The divider drag of `workspaceId`'s stage, whose open team is framed as
 * `ask` — none at the cards level — its members named by `nameOf`.
 */
export function useDividerDrag(workspaceId: string, ask: FrameAsk | null, nameOf: (paneId: string) => string | null): DividerDrag {
  const drags = useDragManager();
  const gesture = useRuntimePart("stageGesture");
  const pinned = useSyncExternalStore(gesture.subscribe, gesture.getSnapshot);
  const latest = useRef({ workspaceId, ask, nameOf });
  latest.current = { workspaceId, ask, nameOf };
  const box = useRef<HTMLElement | null>(null);
  const labels = useRef(new Map<string, HTMLElement>());
  const written = useRef(new WeakMap<HTMLElement, Written>());
  const pressed = useRef<Press | null>(null);
  const overwritten = useRef<Overwritten | null>(null);

  /** The gesture's lines handed back to the grid as React wrote them. */
  const handBack = useCallback(() => {
    const was = overwritten.current;
    if (was === null) return;
    overwritten.current = null;
    for (const line of was.lines) was.grid.style.setProperty(line.name, line.value);
  }, []);

  /** The press's travel written on the stage, if its picture is pinned. */
  const paint = useCallback(() => {
    const travel = pressed.current?.travel ?? null;
    const shown = tracked(gesture.getSnapshot());
    const grid = box.current;
    if (travel === null || shown === null || grid === null) return;
    const { nameOf } = latest.current;
    const was = overwritten.current;
    if (was !== null && (was.grid !== grid || was.shown !== shown)) handBack();
    overwritten.current ??= { grid, shown, lines: drawn(shown, AT_PRESS, nameOf).lines };
    const { lines, tiles } = drawn(shown, travel, nameOf);
    for (const line of lines) grid.style.setProperty(line.name, line.value);
    for (const tile of tiles) {
      const label = labels.current.get(tile.pane);
      if (label === undefined) continue;
      const last = written.current.get(label);
      if (last?.text !== tile.text) label.textContent = tile.text;
      if (last?.dim !== tile.dim) label.toggleAttribute("data-dim", tile.dim);
      written.current.set(label, { text: tile.text, dim: tile.dim });
    }
  }, [gesture, handBack]);

  /** `event`'s press of a `source` handed to the drag manager, holding
   * `tiles`: from STAGE_DRAG_START_PX on, a gesture begun by `start`, its
   * travel written at most once a frame, let go by `release` with the
   * travel at the drop, or called off. */
  const begin = useCallback(
    (event: ReactPointerEvent, source: "divider" | "corner", tiles: readonly string[], start: () => void, release: (travel: Travel) => void) => {
      const own: Press = { end: () => {}, travel: null, frame: 0, started: false };
      const end = drags.start(event.nativeEvent, {
        source,
        tiles,
        startThresholdPx: STAGE_DRAG_START_PX,
        onStart: () => {
          own.started = true;
          start();
        },
        onMove: ({ delta }) => {
          own.travel = delta;
          if (own.frame !== 0) return;
          own.frame = requestAnimationFrame(() => {
            own.frame = 0;
            if (pressed.current === own) paint();
          });
        },
        onDrop: ({ delta }) => {
          over(own, pressed);
          release(delta);
        },
        onCancel: () => {
          over(own, pressed);
          gesture.cancel();
        },
      });
      // A press refused leaves the stage's own press, and its end, as they were.
      if (end === null) return;
      own.end = end;
      pressed.current = own;
    },
    [drags, gesture, paint],
  );

  const press = useCallback(
    (event: ReactPointerEvent, divider: Divider) => {
      const asked = gestureAsk(latest.current, divider, event.altKey);
      if (asked === null) return;
      const along = lineAxis(divider.axis);
      begin(
        event,
        "divider",
        [divider.between.before, divider.between.after],
        () => gesture.start(asked),
        (travel) => void gesture.release(travel[along]),
      );
    },
    [begin, gesture],
  );

  const equalize = useCallback(
    (event: ReactMouseEvent, divider: Divider) => {
      const asked = gestureAsk(latest.current, divider, event.altKey);
      if (asked !== null) void gesture.equalize(asked);
    },
    [gesture],
  );

  /** The corner of `frame` a press caught by `corner`'s handle at
   * `event`'s point belongs to: measured from the handle's centre, in the
   * grid's box; `corner` with no grid. */
  const cornerOf = useCallback((event: ReactMouseEvent, frame: Frame, corner: Corner): Corner => {
    const grid = box.current;
    if (grid === null) return corner;
    const { width, height } = grid.getBoundingClientRect();
    const handle = event.currentTarget.getBoundingClientRect();
    const off = { x: event.clientX - (handle.left + handle.width / 2), y: event.clientY - (handle.top + handle.height / 2) };
    return cornerNearest(frame, { width, height }, corner, off);
  }, []);

  const pressCorner = useCallback(
    (event: ReactPointerEvent, frame: Frame, pressed: Corner) => {
      const corner = cornerOf(event, frame, pressed);
      const asked = cornerGestureAsk(latest.current, corner, event.altKey);
      if (asked === null) return;
      begin(
        event,
        "corner",
        cornerMembers(corner),
        () => gesture.startCorner(asked),
        (travel) => void gesture.releaseCorner(travel),
      );
    },
    [begin, cornerOf, gesture],
  );

  const equalizeCorner = useCallback(
    (event: ReactMouseEvent, frame: Frame, pressed: Corner) => {
      const asked = cornerGestureAsk(latest.current, cornerOf(event, frame, pressed), event.altKey);
      if (asked !== null) void gesture.equalizeCorner(asked);
    },
    [cornerOf, gesture],
  );

  const grid = useCallback((element: HTMLElement | null) => {
    box.current = element;
  }, []);

  const label = useCallback((pane: string, element: HTMLElement | null) => {
    if (element === null) labels.current.delete(pane);
    else labels.current.set(pane, element);
  }, []);

  // After every commit: the picture pinned since the last move, and a
  // render that laid the gesture's lines back where the press left them,
  // are written over with the travel held.
  useLayoutEffect(() => {
    paint();
  });

  // The picture going — the gesture over, or another pinned — its lines
  // are handed back as the store tells it, before React renders what
  // follows.
  useEffect(
    () =>
      gesture.subscribe(() => {
        const was = overwritten.current;
        if (was !== null && was.shown !== gesture.getSnapshot()) handBack();
      }),
    [gesture, handBack],
  );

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

  const pinnedHere = useCallback((on: string) => tracked(pinnedOn(pinned, on)), [pinned]);

  return { press, equalize, pressCorner, equalizeCorner, grid, label, pinnedOn: pinnedHere };
}
