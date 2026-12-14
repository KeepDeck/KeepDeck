/**
 * A divider's drag on the stage, as the page wires it: the press handed to
 * the app's one drag manager, the gesture's owner (`stageGesture`) told when
 * it starts, ends and is called off, and in between what moves written
 * straight on the stage — no render asked for it.
 *
 * - A press is a gesture from `STAGE_DRAG_START_PX` of travel; short of it,
 *   it stays a click. The drag holds the two members the divider stands
 *   between: the deck taking either off the grid ends it, as everything
 *   else the manager ends a drag for does — Escape, the window lost or
 *   resized, a context menu, an item of the menu, another workspace or team
 *   in front.
 * - Its travel is the cursor's along the divider's axis from the press. At
 *   most once a frame, while the press's picture is pinned, the point of the
 *   track it stands at (`trackPoint`) is written as one custom property of
 *   the grid's box — the gesture's line (`gestureLine`), which everything
 *   the gesture moves rides — and the labels of the tiles whose words
 *   changed (`gestureView`) get their text and their dimming. Before the
 *   picture is in, the travel is kept and written once it is.
 * - The gesture's line is one of the grid's box's own lines, which React
 *   writes from the picture and writes again only where their values
 *   change. As the picture goes, before React lays what follows, the line
 *   is handed back as React wrote it: else a frame that lays a line of its
 *   own where the gesture's stood, at the press's value, would keep the
 *   travel there.
 * - Let go, the travel goes to the gesture's release; called off, the
 *   gesture is cancelled; ⌥ at the press moves the divider alone.
 * - A double-click asks the divider's split equal, ⌥ its own segment only.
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
import type { Divider } from "../ipc/generated/arrangement/Divider";
import type { FrameAsk } from "../ipc/generated/arrangement/FrameAsk";
import { gestureLine, lineAxis, type LineProperty } from "../presentation/stage/stageCss";
import { gestureView, trackPoint } from "../presentation/stage/trackPoint";
import { STAGE_DRAG_START_PX, useDragManager } from "../ui/dragManager";
import { useRuntimePart } from "./runtimeContext";
import { pinnedOn, type GestureAsk, type PinnedGesture } from "./stageGesture";

/** A divider's drag as the stage holds it. */
export interface DividerDrag {
  /** A divider's handle pressed. */
  press(event: ReactPointerEvent, divider: Divider): void;
  /** A divider's handle double-clicked. */
  equalize(event: ReactMouseEvent, divider: Divider): void;
  /** The grid's box, which the gesture's line is written on. */
  grid: RefCallback<HTMLElement>;
  /** Each tile's label of the gesture's layer, by its pane, as it mounts;
   * null as it goes. */
  label(pane: string, element: HTMLElement | null): void;
  /** The press's picture while a gesture pins it on `workspaceId`'s stage;
   * null with none pinned there. */
  pinnedOn(workspaceId: string): PinnedGesture | null;
}

/** A press of this stage's: how its session ends quietly, the axis its
 * travel is read along, the travel last heard — none before the first move
 * — the frame asked to write it, and whether it became a gesture. */
interface Press {
  end: () => void;
  along: "x" | "y";
  travel: number | null;
  frame: number;
  started: boolean;
}

/** What a label was last written: its text and its dimming. */
interface Written {
  text: string;
  dim: boolean;
}

/** The gesture's line written over the grid's own: on `grid`, while
 * `shown` is pinned — and `line`, the property as React wrote it there. */
interface Overwritten {
  grid: HTMLElement;
  shown: PinnedGesture;
  line: LineProperty;
}

/** What `divider` pressed or double-clicked asks of the gesture's owner on
 * `workspaceId`'s stage, its open team framed as `ask` — nothing at the
 * cards level, none framed — ⌥ held moving it alone. */
function gestureAsk({ workspaceId, ask }: { workspaceId: string; ask: FrameAsk | null }, divider: Divider, alt: boolean): GestureAsk | null {
  return ask === null ? null : { workspaceId, team: ask.team, ask, between: divider.between, alone: alt };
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

  /** The gesture's line handed back to the grid as React wrote it. */
  const handBack = useCallback(() => {
    const was = overwritten.current;
    if (was === null) return;
    overwritten.current = null;
    was.grid.style.setProperty(was.line.name, was.line.value);
  }, []);

  /** The press's travel written on the stage, if its picture is pinned. */
  const paint = useCallback(() => {
    const travel = pressed.current?.travel ?? null;
    const shown = gesture.getSnapshot();
    const grid = box.current;
    if (travel === null || shown?.kind !== "divider" || grid === null) return;
    const point = trackPoint(shown.track, travel);
    const was = overwritten.current;
    if (was !== null && (was.grid !== grid || was.shown !== shown)) handBack();
    overwritten.current ??= { grid, shown, line: gestureLine(shown.frame, shown.track, 0) };
    const line = gestureLine(shown.frame, shown.track, point.by);
    grid.style.setProperty(line.name, line.value);
    for (const tile of gestureView(shown.track, point, shown.after, latest.current.nameOf)) {
      const label = labels.current.get(tile.pane);
      if (label === undefined) continue;
      const last = written.current.get(label);
      if (last?.text !== tile.text) label.textContent = tile.text;
      if (last?.dim !== tile.dim) label.toggleAttribute("data-dim", tile.dim);
      written.current.set(label, { text: tile.text, dim: tile.dim });
    }
  }, [gesture, handBack]);

  const press = useCallback(
    (event: ReactPointerEvent, divider: Divider) => {
      const asked = gestureAsk(latest.current, divider, event.altKey);
      if (asked === null) return;
      const own: Press = { end: () => {}, along: lineAxis(divider.axis), travel: null, frame: 0, started: false };
      const end = drags.start(event.nativeEvent, {
        source: "divider",
        tiles: [divider.between.before, divider.between.after],
        startThresholdPx: STAGE_DRAG_START_PX,
        onStart: () => {
          own.started = true;
          gesture.start(asked);
        },
        onMove: ({ delta }) => {
          own.travel = delta[own.along];
          if (own.frame !== 0) return;
          own.frame = requestAnimationFrame(() => {
            own.frame = 0;
            if (pressed.current === own) paint();
          });
        },
        onDrop: ({ delta }) => {
          over(own, pressed);
          void gesture.release(delta[own.along]);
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

  const equalize = useCallback(
    (event: ReactMouseEvent, divider: Divider) => {
      const asked = gestureAsk(latest.current, divider, event.altKey);
      if (asked !== null) void gesture.equalize(asked);
    },
    [gesture],
  );

  const grid = useCallback((element: HTMLElement | null) => {
    box.current = element;
  }, []);

  const label = useCallback((pane: string, element: HTMLElement | null) => {
    if (element === null) labels.current.delete(pane);
    else labels.current.set(pane, element);
  }, []);

  // After every commit: the picture pinned since the last move, and a
  // render that laid the gesture's line back where the press left it, are
  // written over with the travel held.
  useLayoutEffect(() => {
    paint();
  });

  // The picture going — the gesture over, or another pinned — its line is
  // handed back as the store tells it, before React renders what follows.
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

  const pinnedHere = useCallback((on: string) => pinnedOn(pinned, on), [pinned]);

  return { press, equalize, grid, label, pinnedOn: pinnedHere };
}
