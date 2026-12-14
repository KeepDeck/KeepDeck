// @vitest-environment happy-dom
import { act, createElement, Fragment } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { Divider } from "../components/deck/Divider";
import { GestureLabels } from "../components/deck/GestureLabels";
import { deckState, teamedWorkspace } from "../domain/deck/reducer.testSupport";
import type { TrackAnswer } from "../ipc/arrangement";
import type { Divider as DividerAt } from "../ipc/generated/arrangement/Divider";
import type { Frame } from "../ipc/generated/arrangement/Frame";
import type { PressAsk } from "../ipc/generated/arrangement/PressAsk";
import type { TrackAsk } from "../ipc/generated/arrangement/TrackAsk";
import type { StageArea } from "../ipc/generated/terminal/StageArea";
import type { ShapeAsk, ShapeResult } from "../presentation/stage/afterShape";
import { boundaryStyle, dividerStyle } from "../presentation/stage/stageCss";
import { createDragManager, DragManagerProvider, type DragManager } from "../ui/dragManager";
import { pointerEvent } from "../ui/dragManager.test-support";
import { createDeckStore, type DeckStore } from "./deckStore";
import { AppRuntimeProvider } from "./runtimeContext";
import { frameDoor, shownFrame, type FrameDoor } from "./stageFrames.test-support";
import { createStageGesture, type StageGesture } from "./stageGesture";
import { GESTURE_TEAM as ASK, trackAt, type DividerTrack } from "./stageGesture.test-support";
import { createStageMeasure } from "./stageMeasure";
import { useDeckDragCancel } from "./useDeckDragCancel";
import { useDividerDrag } from "./useDividerDrag";

/** The stage's area as the surface last measured it. */
const AREA: StageArea = { width: 1440, height: 860 };

/** The divider between pane-1 and the stack of pane-2 over pane-3, on the
 * frame's third line across; and the one between pane-2 and pane-3, on its
 * third line down. */
const ACROSS: DividerAt = { between: { before: "pane-1", after: "pane-2" }, axis: "across", line: 2, from: { line: 0, px: 0 }, to: { line: 1, px: -6 } };
const DOWN: DividerAt = { between: { before: "pane-2", after: "pane-3" }, axis: "down", line: 2, from: { line: 2, px: 6 }, to: { line: 1, px: -6 } };

/** The team's frame as the stage shows it before the press: its two
 * dividers on lines of their own. */
const FRAME: Frame = {
  ...shownFrame(ASK),
  across: [...shownFrame(ASK).across, { of: 0.5, px: -3 }],
  down: [...shownFrame(ASK).down, { of: 0.5, px: -3 }],
  dividers: [ACROSS, DOWN],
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

/** The members by the names their headers give them. */
const NAMES: Record<string, string> = { "pane-1": "lead", "pane-2": "impl-1", "pane-3": "impl-2" };
const nameOf = (pane: string) => NAMES[pane] ?? null;

/** Where the press starts: on ACROSS's handle. */
const AT = { clientX: 700, clientY: 300 };

/** Past every promise and timer queued so far. */
const flush = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

describe("useDividerDrag — a divider dragged on the stage, through the app's drag manager", () => {
  let root: Root;
  let drags: DragManager;
  let deck: DeckStore;
  let gesture: StageGesture;
  let frames: FrameDoor;
  let tracks: PressAsk[];
  let shapes: [string, string, ShapeAsk][];
  /** The frames asked for, by number; a frame cancelled is gone. */
  let asked: Map<number, FrameRequestCallback>;
  let renders: number;

  /**
   * The stage as the hook serves it: the grid's box — its lines the press's
   * picture's while one is pinned, the frame's before — FRAME's handles in
   * it, and the gesture's labels while it is pinned.
   */
  function Stage() {
    const drag = useDividerDrag("ws-1", ASK, nameOf);
    const pinned = drag.pinnedOn("ws-1");
    renders += 1;
    return createElement(
      "div",
      { className: "deck__grid", ref: drag.grid, style: boundaryStyle(pinned?.frame ?? FRAME, pinned?.rides) },
      FRAME.dividers.map((divider) =>
        createElement(Divider, {
          key: divider.axis,
          style: dividerStyle(divider),
          axis: divider.axis,
          hint: "hint",
          onPointerDown: (event) => drag.press(event, divider),
          onDoubleClick: (event) => drag.equalize(event, divider),
        }),
      ),
      pinned && createElement(GestureLabels, { frame: pinned.frame, labelRef: drag.label }),
    );
  }

  /** The deck's own watch over the drag, as the app runs it. */
  function Watch() {
    useDeckDragCancel(deck);
    return null;
  }

  /** The stage as the app mounts it: under the page's drag manager and the
   * runtime's gesture, the deck watching the drag. */
  const app = (mounted = true) =>
    createElement(
      AppRuntimeProvider,
      { runtime: { stageGesture: gesture } },
      createElement(DragManagerProvider, { manager: drags }, createElement(Fragment, null, createElement(Watch), mounted ? createElement(Stage) : null)),
    );

  beforeEach(() => {
    renders = 0;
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
        workspaces: [teamedWorkspace("ws-1", ["pane-1", "pane-2", "pane-3"])],
        activeId: "ws-1",
        viewByWs: { "ws-1": { teamOpen: "team-1" } },
      }),
    );
    frames = frameDoor();
    const measure = createStageMeasure();
    measure.set({ area: AREA, n: 1, dock: false });
    gesture = createStageGesture({
      track: (ask): Promise<TrackAnswer> => {
        tracks.push(ask);
        return Promise.resolve({ kind: "answered", track: TRACK });
      },
      frame: frames.door,
      stage: {
        shape: (workspaceId, team, ask): Promise<ShapeResult> => {
          shapes.push([workspaceId, team, ask]);
          return Promise.resolve({ kind: "unanswered" });
        },
      },
      measure,
    });
    document.body.innerHTML = "<div id='app'></div>";
    root = createRoot(present(document.getElementById("app"), "the app root"));
    act(() => root.render(app()));
  });

  afterEach(() => {
    act(() => root.unmount());
    // The press let go: the release a cancelled gesture swallows is spent.
    window.dispatchEvent(pointerEvent("pointerup"));
    gesture.dispose();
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

  it("leaves the keyboard in the terminal that held it through a drag and after it: resized, called off, its neighbours minimized", async () => {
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
    // Past the stack's least size: its two minimized, as the stage writes
    // the release's step.
    await draggedTo(160);
    release(160);
    await settle();
    expect(shapes.map(([, , { intent }]) => intent.kind)).toEqual(["resize", "gestureMinimized"]);
    act(() => {
      deck.dispatch({ type: "toggleMinimize", wsId: "ws-1", paneId: "pane-2" });
      deck.dispatch({ type: "toggleMinimize", wsId: "ws-1", paneId: "pane-3" });
    });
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
    act(() => void deck.dispatch({ type: "toggleMinimize", wsId: "ws-1", paneId: "pane-3" }));
    expect(gesture.held()).toBe(true);
    act(() => void deck.dispatch({ type: "toggleMinimize", wsId: "ws-1", paneId: "pane-1" }));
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

  it("calls the gesture off as the stage goes, and writes nothing after", async () => {
    await dragged(30);
    move(60);
    act(() => root.render(app(false)));
    expect(gesture.held()).toBe(false);
    expect(asked.size).toBe(0);
  });
});
