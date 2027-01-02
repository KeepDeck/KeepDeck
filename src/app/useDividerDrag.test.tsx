// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { Corner } from "../components/deck/Corner";
import { Divider } from "../components/deck/Divider";
import { GestureLabels } from "../components/deck/GestureLabels";
import { deckState, teamedProject } from "../domain/deck/reducer.testSupport";
import type { AskAnswer, TrackAnswer } from "../ipc/arrangement";
import type { Corner as CornerAt } from "../ipc/generated/arrangement/Corner";
import type { CornerAsk } from "../ipc/generated/arrangement/CornerAsk";
import type { Divider as DividerAt } from "../ipc/generated/arrangement/Divider";
import type { Frame } from "../ipc/generated/arrangement/Frame";
import type { Intent } from "../ipc/generated/arrangement/Intent";
import type { Outcome } from "../ipc/generated/arrangement/Outcome";
import type { PressAsk } from "../ipc/generated/arrangement/PressAsk";
import type { TrackAsk } from "../ipc/generated/arrangement/TrackAsk";
import type { Way } from "../ipc/generated/arrangement/Way";
import type { StageArea } from "../ipc/generated/terminal/StageArea";
import type { ShapeAsk, ShapeResult } from "../presentation/stage/afterShape";
import { boundaryStyle, cornerPlaces, dividerStyle } from "../presentation/stage/stageCss";
import { createDragManager, DragManagerProvider, type DragManager } from "../ui/dragManager";
import { pointerEvent } from "../ui/dragManager.test-support";
import { createDeckStore, type DeckStore } from "./deckStore";
import { deckQueue } from "./deckWrites.test-support";
import { createHintChannel } from "./hintChannel";
import { AppRuntimeProvider } from "./runtimeContext";
import { createStageActions } from "./stageActions";
import { frameDoor, shownFrame, type FrameDoor } from "./stageFrames.test-support";
import { createStageGesture, type StageGesture, type StageGestureDeps } from "./stageGesture";
import { GESTURE_TEAM as ASK, cornerAt, trackAt, zonesDoor, type CornerTracks, type DividerTrack } from "./stageGesture.test-support";
import { createStageMeasure, type StageMeasures } from "./stageMeasure";
import { cancelDragOnDeck } from "./deckDragCancel";
import { useDividerDrag } from "./useDividerDrag";

/** The stage's area as the surface last measured it. */
const AREA: StageArea = { width: 1440, height: 860 };

/** The divider between pane-1 and the stack of pane-2 over pane-3, on the
 * frame's third line across; and the one between pane-2 and pane-3, on its
 * third line down. */
const ACROSS: DividerAt = { between: { before: "pane-1", after: "pane-2" }, axis: "across", line: 2, from: { line: 0, px: 0 }, to: { line: 1, px: -6 } };
const DOWN: DividerAt = { between: { before: "pane-2", after: "pane-3" }, axis: "down", line: 2, from: { line: 2, px: 6 }, to: { line: 1, px: -6 } };

/** Where DOWN ends on ACROSS: a T. */
const CORNER: CornerAt = { across: [ACROSS.between], down: [DOWN.between] };

/** The team's frame as the stage shows it before the press: its two
 * dividers on lines of their own, and the corner where they meet. */
const FRAME: Frame = {
  ...shownFrame(ASK),
  across: [...shownFrame(ASK).across, { of: 0.5, px: -3 }],
  down: [...shownFrame(ASK).down, { of: 0.5, px: -3 }],
  dividers: [ACROSS, DOWN],
  corners: [CORNER],
};

/** ACROSS's track (trackAt), each tile it moves sized as the boundary goes:
 * pane-1 wider toward the stack, the stack narrower — at its least size
 * 100 px on. */
const TRACK: DividerTrack = {
  ...trackAt(1),
  grids: [
    {
      pane: "pane-1",
      grids: [
        { from: -50, grid: { cols: 20, rows: 40 } },
        { from: 0, grid: { cols: 80, rows: 40 } },
        { from: 10, grid: { cols: 90, rows: 40 } },
      ],
    },
    {
      pane: "pane-2",
      grids: [
        { from: -50, grid: { cols: 140, rows: 20 } },
        { from: 0, grid: { cols: 80, rows: 20 } },
        { from: 10, grid: { cols: 70, rows: 20 } },
        { from: 100, grid: { cols: 20, rows: 20 } },
      ],
    },
    {
      pane: "pane-3",
      grids: [
        { from: -50, grid: { cols: 140, rows: 19 } },
        { from: 0, grid: { cols: 80, rows: 19 } },
        { from: 10, grid: { cols: 70, rows: 19 } },
        { from: 100, grid: { cols: 20, rows: 19 } },
      ],
    },
  ],
};

/** ACROSS at the stage's area, as an intent names it. */
const TRACK_ASK: TrackAsk = { frame: ASK, area: AREA, between: ACROSS.between, alone: false };

/** What a press on ACROSS asks of the track door: its track. */
const PRESS_ASK: PressAsk = { kind: "divider", ...TRACK_ASK };

/** CORNER's two tracks (cornerAt): the vertical boundary's ACROSS's —
 * TRACK's grids — and the horizontal one's, each tile it moves sized as it
 * goes: pane-2 taller toward pane-3, pane-3 shorter — at its least size
 * 40 px on — their columns as at the press. */
const CORNER_TRACKS: CornerTracks = {
  ...cornerAt(1),
  across: { ...cornerAt(1).across, grids: TRACK.grids },
  down: {
    ...cornerAt(1).down,
    grids: [
      {
        pane: "pane-2",
        grids: [
          { from: -40, grid: { cols: 80, rows: 4 } },
          { from: 0, grid: { cols: 80, rows: 20 } },
          { from: 10, grid: { cols: 80, rows: 22 } },
          { from: 40, grid: { cols: 80, rows: 35 } },
        ],
      },
      {
        pane: "pane-3",
        grids: [
          { from: -40, grid: { cols: 80, rows: 35 } },
          { from: 0, grid: { cols: 80, rows: 19 } },
          { from: 10, grid: { cols: 80, rows: 17 } },
          { from: 40, grid: { cols: 80, rows: 4 } },
        ],
      },
    ],
  },
};

/** CORNER at the stage's area, as an intent names it. */
const CORNER_ASK: CornerAsk = { frame: ASK, area: AREA, across: ACROSS.between, down: DOWN.between, alone: false };

/** The members by the names their headers give them. */
const NAMES: Record<string, string> = { "pane-1": "lead", "pane-2": "impl-1", "pane-3": "impl-2" };
const nameOf = (pane: string) => NAMES[pane] ?? null;

/** Where the press starts: on ACROSS's handle. */
const AT = { clientX: 700, clientY: 300 };

/** `way` holding the boundary where its split stands in equal shares, at
 * 20 px: pulled in from 8 px of the cursor's travel, standing from 14 to
 * 26, let go by 32. */
const heldAt20 = (way: Way): Way => ({
  ...way,
  pieces: [
    { from: 0, at: 0, rate: 1 },
    { from: 8, at: 8, rate: 2 },
    { from: 14, at: 20, rate: 0 },
    { from: 26, at: 20, rate: 2 },
    { from: 32, at: 32, rate: 1 },
  ],
  equal: [20],
});

/** Past every promise and timer queued so far. */
const flush = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

describe("useDividerDrag — a divider or a corner dragged on the stage, through the app's drag manager", () => {
  let root: Root;
  let drags: DragManager;
  let stopWatch: () => void;
  let deck: DeckStore;
  let gesture: StageGesture;
  let frames: FrameDoor;
  let tracks: PressAsk[];
  let shapes: [string, string, ShapeAsk][];
  /** The frames asked for, by number; a frame cancelled is gone. */
  let asked: Map<number, FrameRequestCallback>;
  let renders: number;
  let measure: StageMeasures;
  /** The frame the stage shows before a press: FRAME unless a case says. */
  let shown: Frame;
  /** What a test started beside the stage, to go with it. */
  let disposals: (() => void)[];
  /** What the track door answers a divider's press, and a corner's. */
  let answers: { divider: DividerTrack; corner: CornerTracks };

  /** The stage's gesture as the runtime makes it: its press's picture
   * asked of the test's track and frame doors at the stage's last measure,
   * its release and double-click asked of `stage`. */
  const gestureOver = (stage: StageGestureDeps["stage"]) =>
    createStageGesture({
      track: (ask): Promise<TrackAnswer> => {
        tracks.push(ask);
        return Promise.resolve({ kind: "answered", track: ask.kind === "divider" ? answers.divider : answers.corner });
      },
      frame: frames.door,
      zones: zonesDoor().door,
      stage,
      measure,
    });

  /**
   * The stage as the hook serves it: the grid's box — its lines the press's
   * picture's while one is pinned, the frame's before — FRAME's handles in
   * it, its dividers' and its corner's, and the gesture's labels while it
   * is pinned.
   */
  function Stage() {
    const drag = useDividerDrag("ws-1", ASK, nameOf);
    const pinned = drag.pinnedOn("ws-1");
    renders += 1;
    return createElement(
      "div",
      { className: "deck__grid", ref: drag.grid, style: boundaryStyle(pinned?.frame ?? shown, pinned?.rides) },
      shown.dividers.map((divider) =>
        createElement(Divider, {
          key: `${divider.axis}:${divider.between.before}:${divider.between.after}`,
          style: dividerStyle(divider),
          axis: divider.axis,
          hint: "hint",
          onPointerDown: (event) => drag.press(event, divider),
          onDoubleClick: (event) => drag.equalize(event, divider),
        }),
      ),
      cornerPlaces(shown).map(({ corner, key, style }) =>
        createElement(Corner, {
          key,
          style,
          hint: "hint",
          onPointerDown: (event) => drag.pressCorner(event, shown, corner),
          onDoubleClick: (event) => drag.equalizeCorner(event, shown, corner),
        }),
      ),
      pinned && createElement(GestureLabels, { frame: pinned.frame, lines: pinned.lines, labelRef: drag.label }),
    );
  }

  /** The stage as the app mounts it: under the page's drag manager and the
   * runtime's gesture. */
  const app = (mounted = true) =>
    createElement(
      AppRuntimeProvider,
      { runtime: { stageGesture: gesture } },
      createElement(DragManagerProvider, { manager: drags }, mounted ? createElement(Stage) : null),
    );

  beforeEach(() => {
    renders = 0;
    shown = FRAME;
    answers = { divider: TRACK, corner: CORNER_TRACKS };
    tracks = [];
    shapes = [];
    asked = new Map();
    let ids = 0;
    vi.stubGlobal("requestAnimationFrame", (run: FrameRequestCallback) => {
      ids += 1;
      asked.set(ids, run);
      return ids;
    });
    vi.stubGlobal("cancelAnimationFrame", (id: number) => asked.delete(id));
    drags = createDragManager();
    deck = createDeckStore(
      deckState({
        projects: [teamedProject("ws-1", ["pane-1", "pane-2", "pane-3"])],
        activeId: "ws-1",
        viewByProject: { "ws-1": { teamOpen: "team-1" } },
      }),
    );
    // The deck's own watch over the drag, as the app runs it.
    stopWatch = cancelDragOnDeck(deck, drags);
    disposals = [];
    frames = frameDoor();
    measure = createStageMeasure();
    measure.set({ area: AREA, n: 1 });
    gesture = gestureOver({
      shape: (projectId, team, ask): Promise<ShapeResult> => {
        shapes.push([projectId, team, ask]);
        return Promise.resolve({ kind: "unanswered" });
      },
    });
    document.body.innerHTML = "<div id='app'></div>";
    root = createRoot(present(document.getElementById("app"), "the app root"));
    act(() => root.render(app()));
  });

  afterEach(() => {
    act(() => root.unmount());
    stopWatch();
    // The press let go: the release a cancelled gesture swallows is spent.
    window.dispatchEvent(pointerEvent("pointerup"));
    gesture.dispose();
    for (const dispose of disposals.splice(0)) dispose();
    document.body.innerHTML = "";
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  const handle = (axis: "across" | "down") =>
    present(document.querySelector<HTMLElement>(`.deck__divider--${axis}`), `the ${axis} handle`);
  const grid = () => present(document.querySelector<HTMLElement>(".deck__grid"), "the grid");
  /** Each tile's label of the gesture's layer, by its pane, in the frame's order. */
  const labels = () =>
    [...document.querySelectorAll<HTMLElement>(".deck__gesture-label")].map((label) => [label.textContent, label.hasAttribute("data-dim")]);
  /** The gesture's line, as the grid holds it. */
  const line = () => grid().style.getPropertyValue("--kd-x2");
  /** The axes whose lines the grid says are lit. */
  const lit = () => (["across", "down"] as const).filter((axis) => grid().hasAttribute(`data-lit-${axis}`));

  /** ACROSS's handle pressed, ⌥ held if `alt`. */
  const press = (alt = false, axis: "across" | "down" = "across") =>
    act(() => void handle(axis).dispatchEvent(pointerEvent("pointerdown", { ...AT, altKey: alt, buttons: 1 })));
  /** The pointer moved to `dx`, `dy` from the press, the button held. */
  const move = (dx: number, dy = 0) =>
    act(() => void window.dispatchEvent(pointerEvent("pointermove", { clientX: AT.clientX + dx, clientY: AT.clientY + dy, buttons: 1 })));
  /** The pointer let go at `dx`, `dy` from the press. */
  const release = (dx: number, dy = 0) =>
    act(() => void window.dispatchEvent(pointerEvent("pointerup", { clientX: AT.clientX + dx, clientY: AT.clientY + dy })));
  /** The frames asked for so far run, as the next paint runs them. */
  const paint = () =>
    act(() => {
      const due = [...asked.values()];
      asked.clear();
      for (const run of due) run(0);
    });
  /** The press's picture in: the track and the frames answered. */
  const settle = () => act(async () => flush());
  /** ACROSS pressed and dragged `dx` px, its picture pinned and painted. */
  const dragged = async (dx: number, alt = false) => {
    press(alt);
    move(dx);
    await settle();
    paint();
  };

  it("leaves a press that moves under 5 px a click: no gesture, nothing asked, nothing written", async () => {
    press();
    move(4);
    await settle();
    expect(gesture.held()).toBe(false);
    expect(tracks).toEqual([]);
    expect(asked.size).toBe(0);
    release(4);
    await settle();
    expect(shapes).toEqual([]);
    expect(line()).toBe("calc(0.5 * 100% + -3px)");
  });

  it("starts the gesture from 5 px on the divider pressed, holding the two it stands between", async () => {
    press();
    move(5);
    expect(gesture.held()).toBe(true);
    expect(drags.current()).toEqual({ tiles: ["pane-1", "pane-2"] });
    await settle();
    expect(tracks).toEqual([PRESS_ASK]);
    const picture = gesture.getSnapshot();
    expect(picture?.kind === "divider" ? picture.track : null).toBe(TRACK);
  });

  it("writes one property a frame, the gesture's line at the travel last heard, however many moves came", async () => {
    await dragged(10);
    const set = vi.spyOn(CSSStyleDeclaration.prototype, "setProperty");
    move(20);
    move(30);
    move(40);
    expect(set).not.toHaveBeenCalled();
    paint();
    expect(set.mock.calls).toEqual([["--kd-x2", "calc(0.5 * 100% + 37px)"]]);
    expect(line()).toBe("calc(0.5 * 100% + 37px)");
    move(25);
    paint();
    expect(set.mock.calls).toHaveLength(2);
    expect(line()).toBe("calc(0.5 * 100% + 22px)");
    paint();
    expect(set.mock.calls).toHaveLength(2);
  });

  it("keeps the travel until the press's picture is in, and writes it once it is", async () => {
    frames.hold();
    press();
    move(30);
    await settle();
    paint();
    expect(gesture.getSnapshot()).toBeNull();
    expect(line()).toBe("calc(0.5 * 100% + -3px)");
    frames.release();
    await settle();
    expect(gesture.getSnapshot()).not.toBeNull();
    expect(line()).toBe("calc(0.5 * 100% + 27px)");
    expect(labels()).toEqual([
      ["90×40", false],
      ["70×20", false],
      ["70×19", false],
    ]);
  });

  it("writes the labels' words and dimming as the travel goes, with no render", async () => {
    await dragged(30);
    const before = renders;
    expect(labels()).toEqual([
      ["90×40", false],
      ["70×20", false],
      ["70×19", false],
    ]);
    move(130);
    paint();
    expect(labels()).toEqual([
      ["", false],
      ["20×20\nRelease to minimize 2 agents", true],
      ["20×19", true],
    ]);
    move(-20);
    paint();
    expect(labels()).toEqual([
      ["20×40", false],
      ["140×20", false],
      ["140×19", false],
    ]);
    expect(renders).toBe(before);
  });

  it("writes only the labels whose words changed", async () => {
    await dragged(30);
    const [first] = document.querySelectorAll<HTMLElement>(".deck__gesture-label");
    first.textContent = "untouched";
    move(110);
    paint();
    expect(labels()).toEqual([
      ["untouched", false],
      ["20×20\n20 columns · drag on to minimize", false],
      ["20×19", false],
    ]);
  });

  it("hands the release its travel along the divider's axis", async () => {
    await dragged(30);
    move(35);
    release(40, 7);
    await settle();
    expect(shapes).toEqual([["ws-1", "team-1", { intent: { kind: "resize", track: TRACK_ASK, by: 40 }, asker: "divider" }]]);
    expect(asked.size).toBe(0);
  });

  it("leaves the keyboard in the terminal that held it through a drag and after it: resized, called off, its neighbours minimized by the stage's writer", async () => {
    // The stage's writer the app runs, over the deck's one queue of
    // writes, each item asked of an ask door that answers as the machine
    // does: the resize applied, then the stack's two minimized.
    const queue = deckQueue(deck);
    const hints = createHintChannel();
    disposals.push(queue.dispose, hints.dispose);
    const outcomes: Outcome[] = [
      { kind: "applied", step: { kind: "resized" } },
      { kind: "visibility", attempt: 2, change: "hide", panes: ["pane-2", "pane-3"] },
      { kind: "applied", step: { kind: "minimized", panes: ["pane-2", "pane-3"] } },
    ];
    const intents: Intent[] = [];
    const ask = (_team: string, intent: Intent): Promise<AskAnswer> => {
      intents.push(intent);
      const outcome = outcomes.shift();
      return Promise.resolve(outcome === undefined ? { kind: "fault", fault: { kind: "unreachable", error: "no answer" } } : { kind: "answered", answered: { rev: queue.door.rev, outcome } });
    };
    gesture.dispose();
    gesture = gestureOver(createStageActions(queue.writes, hints, { ask }));
    act(() => root.render(app()));
    await settle();
    // The selected member's terminal holds the keyboard: a key is its while
    // its input has the focus.
    const input = document.body.appendChild(document.createElement("textarea"));
    const typed: string[] = [];
    input.addEventListener("keydown", (event) => typed.push(event.key));
    act(() => input.focus());
    /** A key the person presses, where the focus is. */
    const key = (name: string) => act(() => void document.activeElement?.dispatchEvent(new KeyboardEvent("keydown", { key: name, bubbles: true })));
    /** ACROSS's handle pressed as a browser presses it: the pointer down,
     * then its mousedown — on which, unless it is cancelled, the browser
     * takes the focus off the element holding it, the handle being none to
     * hold it. */
    const pressed = () =>
      act(() => {
        handle("across").dispatchEvent(pointerEvent("pointerdown", { ...AT, buttons: 1 }));
        const down = new MouseEvent("mousedown", { bubbles: true, cancelable: true });
        if (handle("across").dispatchEvent(down) && document.activeElement instanceof HTMLElement) document.activeElement.blur();
      });
    const draggedTo = async (dx: number) => {
      pressed();
      move(dx);
      await settle();
      paint();
    };

    await draggedTo(30);
    release(30);
    await settle();
    key("a");
    // The Escape that calls a gesture off is the gesture's; the next is the
    // terminal's.
    await draggedTo(30);
    key("Escape");
    expect(gesture.getSnapshot()).toBeNull();
    key("Escape");
    // Past the stack's least size: its two minimized by the release's
    // step, as the stage's writer takes it.
    await draggedTo(160);
    release(160);
    await settle();
    expect(intents.map((intent) => intent.kind)).toEqual(["resize", "gestureMinimized", "visibilityWritten"]);
    expect(deck.getSnapshot().viewByProject["ws-1"]?.minimized).toEqual(["pane-2", "pane-3"]);
    key("b");
    expect([document.activeElement, typed]).toEqual([input, ["a", "Escape", "b"]]);
  });

  it("reads a divider down along its own axis: down the stage", async () => {
    press(false, "down");
    move(3, 20);
    await settle();
    release(50, 20);
    await settle();
    expect(shapes).toEqual([
      ["ws-1", "team-1", { intent: { kind: "resize", track: { ...TRACK_ASK, between: DOWN.between }, by: 20 }, asker: "divider" }],
    ]);
  });

  it("calls the gesture off on Escape: nothing asked, the picture and the hold gone", async () => {
    await dragged(30);
    move(60);
    act(() => void window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" })));
    expect(gesture.held()).toBe(false);
    expect(gesture.getSnapshot()).toBeNull();
    expect(asked.size).toBe(0);
    expect(document.querySelector(".deck__gesture")).toBeNull();
    release(60);
    await settle();
    expect(shapes).toEqual([]);
  });

  it("leaves the grid its own line as the picture goes, where the frame that follows lays the line the gesture rode", async () => {
    // FRAME lays its third line across where the press's picture lays the
    // gesture's, at the press: going back to FRAME, React writes nothing
    // there.
    const own = boundaryStyle(FRAME)["--kd-x2"];
    await dragged(30);
    expect(line()).toBe("calc(0.5 * 100% + 27px)");
    release(30);
    await settle();
    expect(gesture.getSnapshot()).toBeNull();
    expect(line()).toBe(own);
    await dragged(-20);
    expect(line()).toBe("calc(0.5 * 100% + -23px)");
    act(() => void window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" })));
    expect(gesture.getSnapshot()).toBeNull();
    expect(line()).toBe(own);
  });

  it("is called off when the deck takes a member it stands between off the grid, and not another", async () => {
    await dragged(30);
    act(() => void deck.dispatch({ type: "toggleMinimize", projectId: "ws-1", paneId: "pane-3" }));
    expect(gesture.held()).toBe(true);
    act(() => void deck.dispatch({ type: "toggleMinimize", projectId: "ws-1", paneId: "pane-1" }));
    expect(gesture.held()).toBe(false);
    expect(gesture.getSnapshot()).toBeNull();
  });

  it("moves the divider alone with ⌥ held at the press", async () => {
    await dragged(30, true);
    expect(tracks).toEqual([{ ...PRESS_ASK, alone: true }]);
    release(30);
    await settle();
    expect(shapes).toEqual([["ws-1", "team-1", { intent: { kind: "resize", track: { ...TRACK_ASK, alone: true }, by: 30 }, asker: "divider" }]]);
  });

  it("asks the divider's split equal on a double-click, its own segment alone with ⌥", async () => {
    act(() => void handle("across").dispatchEvent(new MouseEvent("dblclick", { bubbles: true })));
    act(() => void handle("down").dispatchEvent(new MouseEvent("dblclick", { bubbles: true, altKey: true })));
    await settle();
    expect(shapes).toEqual([
      ["ws-1", "team-1", { intent: { kind: "equalize", track: TRACK_ASK }, asker: "divider" }],
      ["ws-1", "team-1", { intent: { kind: "equalize", track: { ...TRACK_ASK, between: DOWN.between, alone: true } }, asker: "divider" }],
    ]);
    expect(gesture.held()).toBe(false);
  });

  it("draws nothing of its own over a move's picture: no labels, the grid's lines its own", async () => {
    const own = line();
    act(() => gesture.startMove({ projectId: "ws-1", team: "team-1", ask: ASK, source: "pane-3" }));
    await settle();
    paint();
    expect(gesture.getSnapshot()).toMatchObject({ kind: "move" });
    expect(document.querySelector(".deck__gesture")).toBeNull();
    expect(line()).toBe(own);
  });

  it("calls the gesture off as the stage goes, and writes nothing after", async () => {
    await dragged(30);
    move(60);
    act(() => root.render(app(false)));
    expect(gesture.held()).toBe(false);
    expect(asked.size).toBe(0);
  });

  it("lights the lines of the divider's axis while its line stands in equal shares, none off it, and none once the picture goes", async () => {
    answers.divider = { ...TRACK, after: heldAt20(TRACK.after) };
    await dragged(10);
    expect(lit()).toEqual([]);
    move(20);
    paint();
    expect(lit()).toEqual(["across"]);
    move(40);
    paint();
    expect(lit()).toEqual([]);
    move(16);
    paint();
    expect(lit()).toEqual(["across"]);
    act(() => void window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" })));
    expect(gesture.getSnapshot()).toBeNull();
    expect(lit()).toEqual([]);
  });

  describe("a corner dragged", () => {
    const corner = () => present(document.querySelector<HTMLElement>(".deck__corner"), "the corner's handle");
    /** The gesture's line down, as the grid holds it. */
    const lineDown = () => grid().style.getPropertyValue("--kd-y2");
    /** CORNER's handle pressed, ⌥ held if `alt`. */
    const pressCorner = (alt = false) =>
      act(() => void corner().dispatchEvent(pointerEvent("pointerdown", { ...AT, altKey: alt, buttons: 1 })));
    /** CORNER pressed and dragged `dx`, `dy` px, its picture pinned and
     * painted. */
    const draggedCorner = async (dx: number, dy: number, alt = false) => {
      pressCorner(alt);
      move(dx, dy);
      await settle();
      paint();
    };

    it("leaves a press that moves under 5 px a click: no gesture, nothing asked, nothing written", async () => {
      pressCorner();
      move(3, 3);
      await settle();
      expect(gesture.held()).toBe(false);
      expect(tracks).toEqual([]);
      expect(asked.size).toBe(0);
      release(3, 3);
      await settle();
      expect(shapes).toEqual([]);
      expect([line(), lineDown()]).toEqual(["calc(0.5 * 100% + -3px)", "calc(0.5 * 100% + -3px)"]);
    });

    it("starts the gesture from 5 px on the corner pressed, holding the members of every divider that meets there, each once", async () => {
      pressCorner();
      move(4, 3);
      expect(gesture.held()).toBe(true);
      expect(drags.current()).toEqual({ tiles: ["pane-1", "pane-2", "pane-3"] });
      await settle();
      expect(tracks).toEqual([{ kind: "corner", ...CORNER_ASK }]);
      expect(gesture.getSnapshot()).toMatchObject({ kind: "corner", corner: CORNER_TRACKS });
    });

    it("writes exactly two properties a frame — the vertical boundary's line, then the horizontal one's — at the travel last heard, however many moves came", async () => {
      await draggedCorner(10, 5);
      const set = vi.spyOn(CSSStyleDeclaration.prototype, "setProperty");
      move(20, 10);
      move(30, 25);
      expect(set).not.toHaveBeenCalled();
      paint();
      expect(set.mock.calls).toEqual([
        ["--kd-x2", "calc(0.5 * 100% + 27px)"],
        ["--kd-y2", "calc(0.5 * 100% + 22px)"],
      ]);
      // Each boundary on its own track: down, pane-3's least size 40 px on.
      move(-20, 90);
      paint();
      expect(set.mock.calls).toHaveLength(4);
      expect([line(), lineDown()]).toEqual(["calc(0.5 * 100% + -23px)", "calc(0.5 * 100% + 37px)"]);
      paint();
      expect(set.mock.calls).toHaveLength(4);
    });

    it("writes the labels of every tile the corner sizes — columns by the vertical boundary, rows by the horizontal one — and the dimming past either least size, with no render", async () => {
      await draggedCorner(30, 15);
      const before = renders;
      expect(labels()).toEqual([
        ["90×40", false],
        ["70×22", false],
        ["70×17", false],
      ]);
      // Down past pane-2's least size: pane-2 minimized by a release here.
      move(30, -70);
      paint();
      expect(labels()).toEqual([
        ["", false],
        ["70×4\nRelease to minimize impl-1", true],
        ["", false],
      ]);
      // Across past the stack's least size too: the stack minimized.
      move(130, -70);
      paint();
      expect(labels()).toEqual([
        ["", false],
        ["20×4\nRelease to minimize 2 agents", true],
        ["20×35", true],
      ]);
      move(-20, 15);
      paint();
      expect(labels()).toEqual([
        ["20×40", false],
        ["140×22", false],
        ["140×17", false],
      ]);
      expect(renders).toBe(before);
    });

    it("hands the release its travel both ways", async () => {
      await draggedCorner(30, 15);
      release(40, 7);
      await settle();
      expect(shapes).toEqual([["ws-1", "team-1", { intent: { kind: "resizeCorner", corner: CORNER_ASK, by: { across: 40, down: 7 } }, asker: "divider" }]]);
      expect(asked.size).toBe(0);
    });

    it("lights the lines of each axis by its own boundary", async () => {
      answers.corner = { ...CORNER_TRACKS, down: { ...CORNER_TRACKS.down, after: heldAt20(CORNER_TRACKS.down.after) } };
      await draggedCorner(30, 20);
      expect(lit()).toEqual(["down"]);
      move(30, 10);
      paint();
      expect(lit()).toEqual([]);
    });

    it("hands both lines back to the grid as React wrote them as the picture goes", async () => {
      const own = boundaryStyle(FRAME);
      await draggedCorner(30, 15);
      expect([line(), lineDown()]).toEqual(["calc(0.5 * 100% + 27px)", "calc(0.5 * 100% + 12px)"]);
      act(() => void window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" })));
      expect(gesture.getSnapshot()).toBeNull();
      expect([line(), lineDown()]).toEqual([own["--kd-x2"], own["--kd-y2"]]);
    });

    it("calls the gesture off on Escape: nothing asked, the picture and the hold gone", async () => {
      await draggedCorner(30, 15);
      act(() => void window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" })));
      expect(gesture.held()).toBe(false);
      expect(gesture.getSnapshot()).toBeNull();
      expect(asked.size).toBe(0);
      release(30, 15);
      await settle();
      expect(shapes).toEqual([]);
    });

    it("is called off when the deck takes a member of either axis's divider off the grid", async () => {
      await draggedCorner(30, 15);
      act(() => void deck.dispatch({ type: "toggleMinimize", projectId: "ws-1", paneId: "pane-3" }));
      expect(gesture.held()).toBe(false);
      expect(gesture.getSnapshot()).toBeNull();
    });

    it("moves the corner's boundaries alone with ⌥ held at the press", async () => {
      await draggedCorner(30, 15, true);
      expect(tracks).toEqual([{ kind: "corner", ...CORNER_ASK, alone: true }]);
      release(30, 15);
      await settle();
      expect(shapes).toEqual([
        ["ws-1", "team-1", { intent: { kind: "resizeCorner", corner: { ...CORNER_ASK, alone: true }, by: { across: 30, down: 15 } }, asker: "divider" }],
      ]);
    });

    it("belongs to the corner nearest the press, whichever handle lies on top where two corners' squares meet", async () => {
      // A second T 7 px under CORNER, on ACROSS's line — its own line a
      // quarter of the box down and 219 px — its handle, drawn after
      // CORNER's, over CORNER's centre. The grid's box stands at (20, 10),
      // AREA in size: CORNER's crossing at (737, 437), the second's at
      // (737, 444); each handle a 20 px square centred 3 px past its
      // crossing, as the stylesheet stands it.
      const below: DividerAt = { between: { before: "pane-3", after: "pane-4" }, axis: "down", line: 3, from: { line: 2, px: 6 }, to: { line: 1, px: -6 } };
      shown = {
        ...FRAME,
        down: [...FRAME.down, { of: 0.25, px: 219 }],
        dividers: [ACROSS, DOWN, below],
        corners: [CORNER, { across: [ACROSS.between], down: [below.between] }],
      };
      act(() => root.render(app()));
      grid().getBoundingClientRect = () => DOMRect.fromRect({ x: 20, y: 10, width: AREA.width, height: AREA.height });
      const [own, over] = document.querySelectorAll<HTMLElement>(".deck__corner");
      own.getBoundingClientRect = () => DOMRect.fromRect({ x: 730, y: 430, width: 20, height: 20 });
      over.getBoundingClientRect = () => DOMRect.fromRect({ x: 730, y: 437, width: 20, height: 20 });
      // On the second's centre, caught by CORNER's handle.
      act(() => void own.dispatchEvent(new MouseEvent("dblclick", { bubbles: true, clientX: 740, clientY: 447 })));
      // 3 px under CORNER's centre, 4 over the second's — though 6 and 1
      // off their crossings: a handle's centre counts, not its crossing.
      act(() => void over.dispatchEvent(new MouseEvent("dblclick", { bubbles: true, clientX: 740, clientY: 443 })));
      await settle();
      expect(shapes).toEqual([
        ["ws-1", "team-1", { intent: { kind: "equalizeCorner", corner: { ...CORNER_ASK, down: below.between } }, asker: "divider" }],
        ["ws-1", "team-1", { intent: { kind: "equalizeCorner", corner: CORNER_ASK }, asker: "divider" }],
      ]);
      // On CORNER's centre, caught by the second's handle over it.
      act(() => void over.dispatchEvent(pointerEvent("pointerdown", { clientX: 740, clientY: 440, buttons: 1 })));
      act(() => void window.dispatchEvent(pointerEvent("pointermove", { clientX: 750, clientY: 450, buttons: 1 })));
      await settle();
      expect(tracks).toEqual([{ kind: "corner", ...CORNER_ASK }]);
    });

    it("asks the splits of both its boundaries equal on a double-click, its own segments alone with ⌥", async () => {
      act(() => void corner().dispatchEvent(new MouseEvent("dblclick", { bubbles: true })));
      act(() => void corner().dispatchEvent(new MouseEvent("dblclick", { bubbles: true, altKey: true })));
      await settle();
      expect(shapes).toEqual([
        ["ws-1", "team-1", { intent: { kind: "equalizeCorner", corner: CORNER_ASK }, asker: "divider" }],
        ["ws-1", "team-1", { intent: { kind: "equalizeCorner", corner: { ...CORNER_ASK, alone: true } }, asker: "divider" }],
      ]);
      expect(gesture.held()).toBe(false);
    });

    it("leaves the keyboard in the terminal that held it through a drag and after it: resized, called off, a side minimized by the stage's writer", async () => {
      // The stage's writer the app runs, over the deck's one queue of
      // writes, each item asked of an ask door that answers as the machine
      // does: the resize applied, then pane-3 minimized.
      const queue = deckQueue(deck);
      const hints = createHintChannel();
      disposals.push(queue.dispose, hints.dispose);
      const outcomes: Outcome[] = [
        { kind: "applied", step: { kind: "resized" } },
        { kind: "visibility", attempt: 2, change: "hide", panes: ["pane-3"] },
        { kind: "applied", step: { kind: "minimized", panes: ["pane-3"] } },
      ];
      const intents: Intent[] = [];
      const ask = (_team: string, intent: Intent): Promise<AskAnswer> => {
        intents.push(intent);
        const outcome = outcomes.shift();
        return Promise.resolve(outcome === undefined ? { kind: "fault", fault: { kind: "unreachable", error: "no answer" } } : { kind: "answered", answered: { rev: queue.door.rev, outcome } });
      };
      gesture.dispose();
      gesture = gestureOver(createStageActions(queue.writes, hints, { ask }));
      act(() => root.render(app()));
      await settle();
      const input = document.body.appendChild(document.createElement("textarea"));
      const typed: string[] = [];
      input.addEventListener("keydown", (event) => typed.push(event.key));
      act(() => input.focus());
      /** A key the person presses, where the focus is. */
      const key = (name: string) => act(() => void document.activeElement?.dispatchEvent(new KeyboardEvent("keydown", { key: name, bubbles: true })));
      /** CORNER's handle pressed as a browser presses it: the pointer down,
       * then its mousedown — on which, unless it is cancelled, the browser
       * takes the focus off the element holding it. */
      const pressedCorner = () =>
        act(() => {
          corner().dispatchEvent(pointerEvent("pointerdown", { ...AT, buttons: 1 }));
          const down = new MouseEvent("mousedown", { bubbles: true, cancelable: true });
          if (corner().dispatchEvent(down) && document.activeElement instanceof HTMLElement) document.activeElement.blur();
        });
      const draggedTo = async (dx: number, dy: number) => {
        pressedCorner();
        move(dx, dy);
        await settle();
        paint();
      };

      await draggedTo(30, 15);
      release(30, 15);
      await settle();
      key("a");
      await draggedTo(30, 15);
      key("Escape");
      expect(gesture.getSnapshot()).toBeNull();
      key("Escape");
      // Down past pane-3's least size: pane-3 minimized by the release's
      // step, as the stage's writer takes it.
      await draggedTo(10, 90);
      release(10, 90);
      await settle();
      expect(intents.map((intent) => intent.kind)).toEqual(["resizeCorner", "gestureMinimized", "visibilityWritten"]);
      expect(deck.getSnapshot().viewByProject["ws-1"]?.minimized).toEqual(["pane-3"]);
      key("b");
      expect([document.activeElement, typed]).toEqual([input, ["a", "Escape", "b"]]);
    });
  });
});
