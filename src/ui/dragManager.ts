import {
  createContext,
  createElement,
  useCallback,
  useContext,
  useEffect,
  useRef,
  type ReactElement,
  type ReactNode,
} from "react";
import { browserClock, reducedMotion } from "@keepdeck/ui-kit/tween";
import { edgeScroll, scrollerOf } from "./edgeScroll";

/** How far a press on the stage goes before it is a drag, px: short of it,
 * it stays a click. One for every drag the stage takes — a path dragged
 * onto a pane, a divider. */
export const STAGE_DRAG_START_PX = 5;

export interface DragPoint {
  x: number;
  y: number;
}

/** How far a drag's label stands off the pointer, right and down, px:
 * beside it, not under it. One for every label a drag carries — a path
 * dragged onto a pane, a tile moved by its header. */
export const DRAG_LABEL_OFF_PX = 12;

/** A drag's `label`, fixed at the window's corner, written beside the
 * pointer at `point`. */
export function placeDragLabel(label: HTMLElement, point: DragPoint): void {
  label.style.transform = `translate(${point.x + DRAG_LABEL_OFF_PX}px, ${point.y + DRAG_LABEL_OFF_PX}px)`;
}

export interface PointerDragFrame<T> {
  source: T;
  pointerId: number;
  start: DragPoint;
  current: DragPoint;
  delta: DragPoint;
  event: PointerEvent | null;
}

/** Why a drag ended unfinished. */
export type CancelReason =
  | "contextmenu"
  | "escape"
  | "lost-window"
  | "prestart-move"
  | "replaced"
  | "resize"
  /** The deck changed what the drag stands on. */
  | "deck"
  /** An item of the native menu was chosen. */
  | "menu";

interface PointerDragSession<T> {
  source: T;
  pointerId: number;
  start: DragPoint;
  current: DragPoint;
  timer: number | null;
  dragging: boolean;
}

export interface PointerDragOptions<T> {
  holdMs?: number;
  startThresholdPx?: number;
  cancelBeforeStartPx?: number;
  suppressClickAfterDrop?: boolean;
  onStart?(frame: PointerDragFrame<T>): void;
  onMove?(frame: PointerDragFrame<T>): void;
  onDrop?(frame: PointerDragFrame<T>): void;
  onCancel?(frame: PointerDragFrame<T>, reason: CancelReason): void;
}

/** One press a consumer hands the manager: what it carries and its drag. */
export interface PointerDrag<T> extends PointerDragOptions<T> {
  source: T;
  /** The stage tiles the drag holds, by pane id: a change of the deck that
   * takes one of them off the stage ends it. */
  tiles?: readonly string[];
  /** Given, the list the press began in scrolls while the drag is near its
   * top or bottom. Told after each step: what lies under a still pointer is
   * another thing then, and no pointer event says so. */
  onEdgeScroll?(frame: PointerDragFrame<T>): void;
}

/** The page's pointer drags: one session for the whole app. It owns the
 * fragile browser pieces — the page's listeners while a press lives, what
 * ends it, click suppression — while each consumer keeps its own
 * hit-testing and drop work. */
export interface DragManager {
  /** Take `event`'s press as the app's one session; the one before it ends
   * as `replaced`, whoever's it was. Answers how its starter ends it
   * quietly, with no callback — its unmount; on a session not its own that
   * does nothing. A press it does not take — not the left button, or not
   * the primary pointer — answers `null`, and the session before it runs
   * on, still its starter's to end. */
  start<T>(event: PointerEvent, drag: PointerDrag<T>): (() => void) | null;
  /** End the session for `reason`; with none, nothing. */
  cancel(reason: CancelReason): void;
  /** The session now, as a change of the deck is weighed against it: the
   * tiles it holds. `null` with none. */
  current(): { tiles: readonly string[] } | null;
}

/** The app's one owner of pointer drags. While a session lives it listens
 * on the window: the pointer's moves and release, its loss (`pointercancel`,
 * the window's blur, the tab hidden), a context menu, the window's resize
 * and Escape end it. The time of a started gesture is the gesture's own: its
 * moves, the pointer leaving what it crosses, its release and an Escape that
 * ends it stop on the window in capture and reach nothing past it — an
 * agent's terminal under the pointer included. A press not yet a gesture
 * leaves them to the page, and an Escape that ends it goes on. A started
 * gesture cancelled while its button is held keeps the rest of that press:
 * its moves, leaves and release reach nothing, and its release clicks
 * nothing. */
export function createDragManager(): DragManager {
  let session: { cancel(reason: CancelReason): void; tiles: readonly string[] } | null = null;

  function start<T>(event: PointerEvent, drag: PointerDrag<T>): (() => void) | null {
    if (event.button !== 0) return null;
    if ("isPrimary" in event && !event.isPrimary) return null;
    session?.cancel("replaced");

    const holdMs = drag.holdMs ?? 0;
    const startThresholdPx = drag.startThresholdPx ?? 0;
    const origin = pointFrom(event);
    const own: PointerDragSession<T> = {
      source: drag.source,
      pointerId: event.pointerId,
      start: origin,
      current: origin,
      timer: null,
      dragging: false,
    };

    const { onEdgeScroll } = drag;
    const list = onEdgeScroll ? scrollerOf(event.target) : null;
    const edge = list && edgeScroll(list, () => onEdgeScroll?.(frameFor(own, null)));

    const end = () => {
      if (session !== live) return;
      session = null;
      edge?.stop();
      if (own.timer !== null) window.clearTimeout(own.timer);
      for (const off of listening) off();
    };

    const cancel = (reason: CancelReason) => {
      if (session !== live) return;
      const frame = frameFor(own, null);
      end();
      if (!own.dragging) return;
      drag.onCancel?.(frame, reason);
      if (reason !== "replaced") keepRestOfPress(own.pointerId);
    };

    const beginDrag = (ev: PointerEvent | null) => {
      if (own.dragging) return;
      if (own.timer !== null) {
        window.clearTimeout(own.timer);
        own.timer = null;
      }
      own.dragging = true;
      drag.onStart?.(frameFor(own, ev));
    };

    const onMove = (ev: PointerEvent) => {
      if (own.pointerId !== ev.pointerId) return;
      own.current = pointFrom(ev);
      const distance = distanceFrom(own.start, own.current);
      if (!own.dragging) {
        if (
          drag.cancelBeforeStartPx !== undefined &&
          distance > drag.cancelBeforeStartPx
        ) {
          cancel("prestart-move");
          return;
        }
        if (holdMs <= 0 && distance >= startThresholdPx) beginDrag(ev);
        else return;
      }
      ev.preventDefault();
      ev.stopPropagation();
      drag.onMove?.(frameFor(own, ev));
      edge?.at(own.current);
    };

    const onUp = (ev: PointerEvent) => {
      if (own.pointerId !== ev.pointerId) return;
      own.current = pointFrom(ev);
      const frame = frameFor(own, ev);
      end();
      if (!own.dragging) return;
      ev.preventDefault();
      ev.stopPropagation();
      drag.onDrop?.(frame);
      if (drag.suppressClickAfterDrop ?? true) suppressNextClick();
    };

    const onLeave = (ev: PointerEvent) => {
      if (own.pointerId === ev.pointerId && own.dragging) ev.stopPropagation();
    };

    const onKeyDown = (ev: KeyboardEvent) => {
      if (ev.key !== "Escape") return;
      // A press not yet a gesture ends, and its Escape goes on: the time
      // of a gesture had not begun.
      const started = own.dragging;
      cancel("escape");
      if (!started) return;
      ev.preventDefault();
      ev.stopImmediatePropagation();
    };

    const onVisibilityChange = () => {
      if (document.visibilityState === "hidden") cancel("lost-window");
    };

    const live = { cancel, tiles: drag.tiles ?? [] };
    session = live;
    document.addEventListener("visibilitychange", onVisibilityChange, true);
    const listening = [
      onWindow("pointermove", onMove, true),
      onWindow("pointerleave", onLeave, true),
      onWindow("pointerup", onUp, true),
      onWindow("pointercancel", () => cancel("lost-window"), true),
      onWindow("blur", () => cancel("lost-window")),
      onWindow("contextmenu", () => cancel("contextmenu"), true),
      onWindow("resize", () => cancel("resize")),
      // The earliest place on an event's path: only a window capture
      // listener set before the session hears a gesture's Escape first.
      onWindow("keydown", onKeyDown, true),
      () => document.removeEventListener("visibilitychange", onVisibilityChange, true),
    ];

    if (holdMs > 0) {
      own.timer = window.setTimeout(() => {
        if (session === live) beginDrag(null);
      }, holdMs);
    } else if (startThresholdPx <= 0) {
      beginDrag(event);
    }
    return end;
  }

  return {
    start,
    cancel: (reason) => session?.cancel(reason),
    current: () => (session ? { tiles: session.tiles } : null),
  };
}

const DragManagerContext = createContext<DragManager | null>(null);

/** Hand the page life's one drag manager to the views under it. */
export function DragManagerProvider({
  manager,
  children,
}: {
  manager: DragManager;
  children?: ReactNode;
}): ReactElement {
  return createElement(DragManagerContext.Provider, { value: manager }, children);
}

/** The page life's drag manager; a view outside its provider is a bug. */
export function useDragManager(): DragManager {
  const manager = useContext(DragManagerContext);
  if (!manager) throw new Error("DragManagerProvider is missing");
  return manager;
}

/** A view's pointer drags, through the app's one manager. The numbers are
 * read when a press starts; the callbacks are the latest at each event. The
 * view's unmount ends its own session quietly. */
export function usePointerDrag<T>(options: PointerDragOptions<T>): {
  startPointerDrag(event: PointerEvent, source: T): void;
} {
  const drags = useDragManager();
  const optionsRef = useRef(options);
  optionsRef.current = options;
  const endRef = useRef<(() => void) | null>(null);

  const startPointerDrag = useCallback(
    (event: PointerEvent, source: T) => {
      const { holdMs, startThresholdPx, cancelBeforeStartPx, suppressClickAfterDrop } =
        optionsRef.current;
      const end = drags.start(event, {
        source,
        holdMs,
        startThresholdPx,
        cancelBeforeStartPx,
        suppressClickAfterDrop,
        onStart: (frame) => optionsRef.current.onStart?.(frame),
        onMove: (frame) => optionsRef.current.onMove?.(frame),
        onDrop: (frame) => optionsRef.current.onDrop?.(frame),
        onCancel: (frame, reason) => optionsRef.current.onCancel?.(frame, reason),
      });
      // A press refused leaves the view's own session, and its end, as they were.
      if (end) endRef.current = end;
    },
    [drags],
  );

  useEffect(() => () => endRef.current?.(), []);

  return { startPointerDrag };
}

export interface ElementRect {
  left: number;
  top: number;
  width: number;
  height: number;
}

export type ElementRectSnapshot = Map<string, ElementRect>;

const activeElementAnimations = new WeakMap<HTMLElement, () => void>();

export function snapshotElementRects(
  elements: Iterable<HTMLElement>,
  idOf: (element: HTMLElement) => string,
): ElementRectSnapshot {
  const snapshot = new Map<string, ElementRect>();
  for (const element of elements) {
    const id = idOf(element);
    if (!id) continue;
    const rect = element.getBoundingClientRect();
    snapshot.set(id, {
      left: rect.left,
      top: rect.top,
      width: rect.width,
      height: rect.height,
    });
  }
  return snapshot;
}

export function animateElementReorder(
  elements: Iterable<HTMLElement>,
  idOf: (element: HTMLElement) => string,
  before: ElementRectSnapshot | null,
  options: { durationMs?: number; easing?: string } = {},
): void {
  if (!before || reducedMotion()) return;
  const durationMs = options.durationMs ?? 140;
  const easing = options.easing ?? "cubic-bezier(0.2, 0, 0, 1)";
  for (const element of elements) {
    const id = idOf(element);
    const previous = before.get(id);
    if (!previous) continue;
    activeElementAnimations.get(element)?.();
    const next = element.getBoundingClientRect();
    const dx = previous.left - next.left;
    const dy = previous.top - next.top;
    if (Math.abs(dx) < 0.5 && Math.abs(dy) < 0.5) continue;
    const oldTransition = element.style.transition;
    const oldTransform = element.style.transform;
    const oldWillChange = element.style.willChange;
    let frame = 0;
    let timeout = 0;
    const cleanup = () => {
      if (activeElementAnimations.get(element) !== cancel) return;
      activeElementAnimations.delete(element);
      element.removeEventListener("transitionend", cleanup);
      window.clearTimeout(timeout);
      element.style.transition = oldTransition;
      element.style.willChange = oldWillChange;
    };
    const cancel = () => {
      if (activeElementAnimations.get(element) !== cancel) return;
      activeElementAnimations.delete(element);
      if (frame) browserClock.cancel(frame);
      element.removeEventListener("transitionend", cleanup);
      window.clearTimeout(timeout);
      element.style.transition = oldTransition;
      element.style.transform = oldTransform;
      element.style.willChange = oldWillChange;
    };
    activeElementAnimations.set(element, cancel);
    element.style.transition = "none";
    element.style.transform = `translate(${dx}px, ${dy}px)`;
    element.style.willChange = "transform";
    void element.offsetWidth;
    frame = browserClock.frame(() => {
      if (activeElementAnimations.get(element) !== cancel) return;
      element.style.transition = `transform ${durationMs}ms ${easing}`;
      element.style.transform = oldTransform;
      timeout = window.setTimeout(cleanup, durationMs + 80);
      element.addEventListener("transitionend", cleanup);
    });
  }
}

export function animateFixedElementToRect(
  element: HTMLElement,
  target: ElementRect,
  options: {
    durationMs?: number;
    easing?: string;
    opacity?: number;
    transform?: string;
    onDone?: () => void;
  } = {},
): () => void {
  const durationMs = options.durationMs ?? 140;
  const easing = options.easing ?? "cubic-bezier(0.2, 0, 0, 1)";
  if (reducedMotion()) {
    options.onDone?.();
    return () => {};
  }

  let done = false;
  let frame = 0;
  const oldTransition = element.style.transition;
  const finish = () => {
    if (done) return;
    done = true;
    if (frame) browserClock.cancel(frame);
    window.clearTimeout(timeout);
    element.removeEventListener("transitionend", finish);
    element.style.transition = oldTransition;
    options.onDone?.();
  };
  const timeout = window.setTimeout(finish, durationMs + 100);
  element.addEventListener("transitionend", finish);
  element.style.transition = [
    `top ${durationMs}ms ${easing}`,
    `left ${durationMs}ms ${easing}`,
    `width ${durationMs}ms ${easing}`,
    `height ${durationMs}ms ${easing}`,
    `opacity ${durationMs}ms ${easing}`,
    `transform ${durationMs}ms ${easing}`,
  ].join(", ");
  void element.offsetWidth;
  frame = browserClock.frame(() => {
    element.style.left = `${target.left}px`;
    element.style.top = `${target.top}px`;
    element.style.width = `${target.width}px`;
    element.style.height = `${target.height}px`;
    if (options.opacity !== undefined) element.style.opacity = `${options.opacity}`;
    if (options.transform !== undefined) element.style.transform = options.transform;
  });
  return () => {
    if (done) return;
    done = true;
    if (frame) browserClock.cancel(frame);
    window.clearTimeout(timeout);
    element.removeEventListener("transitionend", finish);
    element.style.transition = oldTransition;
  };
}

function frameFor<T>(
  session: PointerDragSession<T>,
  event: PointerEvent | null,
): PointerDragFrame<T> {
  return {
    source: session.source,
    pointerId: session.pointerId,
    start: session.start,
    current: session.current,
    delta: {
      x: session.current.x - session.start.x,
      y: session.current.y - session.start.y,
    },
    event,
  };
}

function pointFrom(event: PointerEvent): DragPoint {
  return { x: event.clientX, y: event.clientY };
}

function distanceFrom(a: DragPoint, b: DragPoint): number {
  return Math.hypot(b.x - a.x, b.y - a.y);
}

/** Listen on the window for `type` until the answer is called. */
function onWindow<K extends keyof WindowEventMap>(
  type: K,
  listener: (event: WindowEventMap[K]) => void,
  capture = false,
): () => void {
  window.addEventListener(type, listener, capture);
  return () => window.removeEventListener(type, listener, capture);
}

/** A started gesture was cancelled with its button still held: the rest of
 * that press is still the gesture's. Its moves, the pointer leaving what it
 * crosses and its release stop on the window in capture, reaching nothing on
 * the page — the terminal under the pointer included — and the release
 * clicks nothing. A move or a leave with the button up, or a new press,
 * first means the press was released out of the page's sight: what follows
 * is not its own. */
function keepRestOfPress(pointerId: number): void {
  const forget = () => {
    for (const off of watching) off();
  };
  /** The pointer's move or leave, kept while the press's button is held. */
  const held = (event: PointerEvent) => {
    if (event.pointerId !== pointerId) return;
    if ((event.buttons & 1) === 0) {
      forget();
      return;
    }
    event.stopPropagation();
  };
  const watching = [
    onWindow("pointermove", held, true),
    onWindow("pointerleave", held, true),
    onWindow(
      "pointerup",
      (event) => {
        if (event.pointerId !== pointerId) return;
        event.stopPropagation();
        forget();
        suppressNextClick();
      },
      true,
    ),
    onWindow("pointerdown", forget, true),
  ];
}

function suppressNextClick(): void {
  const onClick = (event: MouseEvent) => {
    event.stopPropagation();
    event.preventDefault();
    cleanup();
  };
  const cleanup = () => document.removeEventListener("click", onClick, true);
  document.addEventListener("click", onClick, true);
  setTimeout(cleanup, 0);
}
