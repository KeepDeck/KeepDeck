// @vitest-environment happy-dom
import { act, createElement, Fragment, type PointerEvent as ReactPointerEvent, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { DROP_BLOCKER_ATTR } from "@keepdeck/ui-kit/dropBlocker";
import { createDeckStore, type DeckStore } from "./deckStore";
import { deckQueue } from "./deckWrites.test-support";
import { createHintChannel } from "./hintChannel";
import { createStageActions, type StageActions } from "./stageActions";
import { AppRuntimeProvider } from "./runtimeContext";
import { shownFrame } from "./stageFrames.test-support";
import { createStageGesture, type StageGesture } from "./stageGesture";
import { GESTURE_TEAM as ASK, trackDoor, zonesDoor, type ZonesDoor } from "./stageGesture.test-support";
import { createStageMeasure } from "./stageMeasure";
import { cancelDragOnDeck } from "./deckDragCancel";
import { deckState, teamedWorkspace } from "../domain/deck/reducer.testSupport";
import type { ZonesAsk } from "../ipc/generated/arrangement/ZonesAsk";
import type { AskAnswer } from "../ipc/arrangement";
import type { StageArea } from "../ipc/generated/terminal/StageArea";
import { createPaneInputFocusController, type PaneInputFocusController } from "../presentation/paneInputFocusController";
import type { ShapeAsk, ShapeResult } from "../presentation/stage/afterShape";
import { dropPreview } from "../presentation/stage/dropZones";
import type { StageFrame } from "../presentation/stage/frameKey";
import { createDragManager, DragManagerProvider, type DragManager } from "../ui/dragManager";
import { pointerEvent } from "../ui/dragManager.test-support";
import { DropPreview, MoveChip } from "../components/deck/DropPreview";
import { useHoleKeyboard } from "../components/agent/useHoleKeyboard";
import { RenameInput } from "../ui/RenameInput";
import { useInlineRename } from "../ui/useInlineRename";
import { useHeaderMove } from "./useHeaderMove";

/** The stage's area as the surface last measured it. */
const AREA: StageArea = { width: 1000, height: 600 };

/** What a move of pane-3 asks of the zones door, at the stage's area. */
const ZONES_ASK: ZonesAsk = { frame: ASK, area: AREA, source: "pane-3" };

/** The team as the stage shows it: every member on a tile. */
const SHOWN: StageFrame = { ask: ASK, frame: shownFrame(ASK) };

/** The members by the names their headers give them. */
const NAMES: Record<string, string> = { "pane-1": "lead", "pane-2": "impl-1", "pane-3": "impl-2" };
const nameOf = (pane: string) => NAMES[pane] ?? pane;

/** Where the grid's box starts in the viewport: the zones (ZONES) lie in
 * px of the box, a point is in px of the viewport. */
const BOX_AT = { left: 100, top: 50 };

/** Points in the viewport over ZONES, the box at BOX_AT: on pane-1's strip
 * on its right (its release lays all three anew), its centre (a swap of the
 * two), its strip on the left (no room) and its strip above (it stays); on
 * the tile moved, pane-3; in the gap off pane-1's right edge, which is no
 * zone. */
const AT_RIGHT = { x: 100 + 480, y: 50 + 300 };
const AT_CENTRE = { x: 100 + 200, y: 50 + 300 };
const AT_LEFT = { x: 100 + 10, y: 50 + 300 };
const AT_ABOVE = { x: 100 + 200, y: 50 + 40 };
const AT_SOURCE = { x: 100 + 800, y: 50 + 500 };

/** Where the press starts: on pane-3's header. */
const AT = { clientX: 100 + 750, clientY: 50 + 310 };

/** Past every promise and timer queued so far. */
const flush = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

function PaneFields({ commit }: { commit: (pane: string, name: string, from: string) => void }) {
  const keyboard = useHoleKeyboard("pane-3", { visible: true, selected: true, keyboardFocusEnabled: true });
  const rename = useInlineRename(commit);
  return (
    <>
      <textarea ref={keyboard.input} aria-label="Terminal input" />
      {rename.editing === null
        ? <button onClick={() => rename.start("pane-3", nameOf("pane-3"))}>Rename pane</button>
        : <RenameInput rename={rename} className="" label="Pane name" />}
      <input aria-label="Search" />
      <textarea aria-label="Notes" />
      <div contentEditable tabIndex={0} aria-label="Message" />
    </>
  );
}

describe("useHeaderMove — a tile moved by its header on the stage, through the app's drag manager", () => {
  let root: Root;
  let drags: DragManager;
  let stopWatch: () => void;
  let deck: DeckStore;
  let gesture: StageGesture;
  /** Where a pane is asked to take the keyboard. */
  let focus: PaneInputFocusController;
  let zones: ZonesDoor;
  let shapes: [string, string, ShapeAsk][];
  /** What the machine answers a shape asked: unanswered at once, unless a
   * case holds it. */
  let answer: () => Promise<ShapeResult>;
  let writeShape: StageActions["shape"];
  /** The frames asked for, by number; a frame cancelled is gone. */
  let asked: Map<number, FrameRequestCallback>;
  let renders: number;
  /** The frame the stage shows: SHOWN unless a case says. */
  let shown: StageFrame | null;
  /** What the grid ref the hook was given was handed, in order. */
  let handed: (HTMLElement | null)[];

  /** The grid the hook is given, which it hands the grid's box on to. */
  const given = (element: HTMLElement | null) => void handed.push(element);

  /**
   * The stage as the hook serves it: the grid's box, a header on each
   * member's tile — on the frame or not, as the deck mounts them all — the
   * move's preview over the box while its picture is pinned, and its chip.
   */
  function Stage() {
    const move = useHeaderMove("ws-1", shown, nameOf, given);
    const moved = move.pinnedOn("ws-1");
    renders += 1;
    return createElement(
      Fragment,
      null,
      createElement(
        "div",
        { className: "deck__gridwrap" },
        createElement(
          "div",
          { className: "deck__grid", ref: move.grid },
          ASK.members.map((pane) =>
            createElement("header", { key: pane, "data-pane": pane, onPointerDown: (event: ReactPointerEvent) => move.press(event, pane) }),
          ),
        ),
        moved && createElement(DropPreview, { view: dropPreview(moved.zones, move.aim, nameOf) }),
      ),
      move.chip && createElement(MoveChip, { name: move.chip.name, chipRef: move.chipRef }),
    );
  }

  const app = (mounted = true, fields?: ReactNode) =>
    createElement(
      AppRuntimeProvider,
      { runtime: { stageGesture: gesture, paneInputFocus: focus, deckStore: deck } },
      createElement(DragManagerProvider, { manager: drags }, mounted ? createElement(Stage) : null, fields),
    );

  beforeEach(() => {
    renders = 0;
    shown = SHOWN;
    shapes = [];
    answer = () => Promise.resolve({ kind: "unanswered" });
    writeShape = () => answer();
    handed = [];
    asked = new Map();
    let ids = 0;
    vi.stubGlobal("requestAnimationFrame", (run: FrameRequestCallback) => {
      ids += 1;
      asked.set(ids, run);
      return ids;
    });
    vi.stubGlobal("cancelAnimationFrame", (id: number) => asked.delete(id));
    drags = createDragManager();
    focus = createPaneInputFocusController();
    deck = createDeckStore(
      deckState({
        workspaces: [teamedWorkspace("ws-1", ["pane-1", "pane-2", "pane-3"])],
        activeId: "ws-1",
        viewByWs: { "ws-1": { teamOpen: "team-1", select: "pane-3" } },
      }),
    );
    // The deck's own watch over the drag, as the app runs it.
    stopWatch = cancelDragOnDeck(deck, drags);
    zones = zonesDoor();
    const measure = createStageMeasure();
    measure.set({ area: AREA, n: 1 });
    gesture = createStageGesture({
      track: trackDoor().door,
      frame: () => Promise.reject(new Error("no frame is asked of a move")),
      zones: zones.door,
      stage: {
        shape: (workspaceId, team, ask): Promise<ShapeResult> => {
          shapes.push([workspaceId, team, ask]);
          return writeShape(workspaceId, team, ask);
        },
      },
      measure,
    });
    document.body.innerHTML = "<div id='app'></div>";
    root = createRoot(present(document.getElementById("app"), "the app root"));
    act(() => root.render(app()));
    Object.defineProperty(grid(), "getBoundingClientRect", {
      value: () => ({ ...BOX_AT, right: BOX_AT.left + AREA.width, bottom: BOX_AT.top + AREA.height, width: AREA.width, height: AREA.height, x: BOX_AT.left, y: BOX_AT.top }),
    });
  });

  afterEach(() => {
    vi.useRealTimers();
    act(() => root.unmount());
    stopWatch();
    // The press let go: the release a cancelled gesture swallows is spent.
    window.dispatchEvent(pointerEvent("pointerup"));
    gesture.dispose();
    document.body.innerHTML = "";
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  const grid = () => present(document.querySelector<HTMLElement>(".deck__grid"), "the grid");
  const header = (pane: string) => present(document.querySelector<HTMLElement>(`header[data-pane='${pane}']`), `${pane}'s header`);
  const chip = () => document.querySelector<HTMLElement>(".deck__move-chip");
  /** What the preview draws: each outline's words, and the "no room" mark's. */
  const preview = () =>
    document.querySelector(".deck__drop") === null
      ? null
      : {
          outlines: [...document.querySelectorAll(".deck__drop-tile--lands")].map((outline) => outline.textContent),
          noRoom: document.querySelector(".deck__drop-tile--noroom")?.textContent ?? null,
        };

  /** pane-3's header pressed. */
  const press = (pane = "pane-3") => act(() => void header(pane).dispatchEvent(pointerEvent("pointerdown", { ...AT, buttons: 1 })));
  /** The pointer moved to `to`, the button held. */
  const move = (to: { x: number; y: number }) =>
    act(() => void window.dispatchEvent(pointerEvent("pointermove", { clientX: to.x, clientY: to.y, buttons: 1 })));
  /** The pointer let go at `to`. */
  const release = (to: { x: number; y: number }) => act(() => void window.dispatchEvent(pointerEvent("pointerup", { clientX: to.x, clientY: to.y })));
  /** The frames asked for so far run, as the next paint runs them. */
  const paint = () =>
    act(() => {
      const due = [...asked.values()];
      asked.clear();
      for (const run of due) run(0);
    });
  /** The zones in. */
  const settle = () => act(async () => flush());
  /** pane-3 grabbed and moved to `to`, its zones pinned and painted. */
  const moved = async (to: { x: number; y: number }) => {
    press();
    move(to);
    await settle();
    paint();
  };

  it("leaves a press that moves under 5 px a click: no gesture, nothing asked, no chip", async () => {
    press();
    move({ x: AT.clientX + 4, y: AT.clientY });
    await settle();
    expect(gesture.held()).toBe(false);
    expect(zones.asked).toEqual([]);
    expect(chip()).toBeNull();
    release({ x: AT.clientX + 4, y: AT.clientY });
    await settle();
    expect(shapes).toEqual([]);
  });

  it("starts the move from 5 px on the tile pressed, holding it, its zones asked at the stage's area, its chip naming it", async () => {
    press();
    move({ x: AT.clientX + 5, y: AT.clientY });
    expect(gesture.held()).toBe(true);
    expect(drags.current()).toEqual({ tiles: ["pane-3"] });
    expect(zones.asked).toEqual([ZONES_ASK]);
    expect(chip()?.textContent).toBe("impl-2");
    await settle();
    expect(gesture.getSnapshot()).toMatchObject({ kind: "move", zones: { source: "pane-3" } });
    expect(preview()).toEqual({ outlines: [], noRoom: null });
  });

  it("writes the chip beside the pointer at most once a frame, where the pointer was last heard, with no render", async () => {
    await moved(AT_SOURCE);
    expect(present(chip(), "the chip").style.transform).toBe(`translate(${AT_SOURCE.x + 12}px, ${AT_SOURCE.y + 12}px)`);
    const before = renders;
    // Over the tile moved all along: aimed at nothing, as before.
    move({ x: 700, y: 400 });
    move({ x: 710, y: 405 });
    expect(present(chip(), "the chip").style.transform).toBe(`translate(${AT_SOURCE.x + 12}px, ${AT_SOURCE.y + 12}px)`);
    expect(asked.size).toBe(1);
    paint();
    expect(present(chip(), "the chip").style.transform).toBe("translate(722px, 417px)");
    expect(renders).toBe(before);
  });

  it("aims at the zone under the pointer, in px of the grid's box, and draws what a release there lands", async () => {
    await moved(AT_RIGHT);
    expect(preview()).toEqual({ outlines: ["lead 29×35", "impl-1 61×35", "impl-2 29×35"], noRoom: null });
    move(AT_CENTRE);
    paint();
    expect(preview()).toEqual({ outlines: ["lead 61×17", "impl-2 61×35"], noRoom: null });
    move(AT_LEFT);
    paint();
    expect(preview()).toEqual({ outlines: [], noRoom: "No room" });
    move(AT_ABOVE);
    paint();
    expect(preview()).toEqual({ outlines: [], noRoom: null });
    move(AT_RIGHT);
    paint();
    move(AT_SOURCE);
    paint();
    expect(preview()).toEqual({ outlines: [], noRoom: null });
  });

  it("renders only when the aim changes — another tile or another zone — not as the pointer moves within one", async () => {
    await moved(AT_RIGHT);
    const aimed = renders;
    move({ x: AT_RIGHT.x + 5, y: AT_RIGHT.y + 40 });
    paint();
    move({ x: AT_RIGHT.x - 5, y: AT_RIGHT.y - 40 });
    paint();
    expect(renders).toBe(aimed);
    move(AT_CENTRE);
    paint();
    expect(renders).toBe(aimed + 1);
  });

  it("aims where the pointer stands once the zones come in, without another move", async () => {
    zones.hold();
    press();
    move(AT_RIGHT);
    paint();
    expect(preview()).toBeNull();
    zones.release();
    await settle();
    expect(preview()).toEqual({ outlines: ["lead 29×35", "impl-1 61×35", "impl-2 29×35"], noRoom: null });
  });

  it("aims at nothing under a surface that covers the stage, whatever zone lies beneath", async () => {
    const dock = document.body.appendChild(document.createElement("div"));
    dock.setAttribute(DROP_BLOCKER_ATTR, "");
    Object.defineProperty(dock, "getBoundingClientRect", { value: () => ({ left: 550, top: 0, right: 700, bottom: 700 }) });
    await moved(AT_RIGHT);
    expect(preview()).toEqual({ outlines: [], noRoom: null });
    release(AT_RIGHT);
    await settle();
    expect(shapes).toEqual([]);
  });

  it("releases the move aimed where the pointer let go: the machine asked to move the tile there, the chip gone", async () => {
    await moved(AT_CENTRE);
    release(AT_RIGHT);
    await settle();
    expect(shapes).toEqual([["ws-1", "team-1", expect.objectContaining({ intent: { kind: "move", zones: ZONES_ASK, target: "pane-1", how: "right" }, asker: "divider" })]]);
    expect(chip()).toBeNull();
    expect(asked.size).toBe(0);
  });

  it("keeps the move's pointer from the terminal under it: its moves, its leaves and its release reach no hole, and the move goes on", async () => {
    const hole = document.body.appendChild(document.createElement("div"));
    const heard: string[] = [];
    for (const type of ["pointermove", "pointerleave", "pointerup"]) hole.addEventListener(type, () => heard.push(type));
    await moved(AT_RIGHT);
    act(() => void hole.dispatchEvent(pointerEvent("pointerleave", { clientX: AT_RIGHT.x, clientY: AT_RIGHT.y, buttons: 1 })));
    act(() => void hole.dispatchEvent(pointerEvent("pointermove", { clientX: AT_CENTRE.x, clientY: AT_CENTRE.y, buttons: 1 })));
    act(() => void hole.dispatchEvent(pointerEvent("pointerup", { clientX: AT_CENTRE.x, clientY: AT_CENTRE.y })));
    await settle();
    expect(heard).toEqual([]);
    expect(shapes).toEqual([["ws-1", "team-1", expect.objectContaining({ intent: { kind: "move", zones: ZONES_ASK, target: "pane-1", how: "swap" }, asker: "divider" })]]);
  });

  it("shows the aim it releases while the release is written, though the pointer let go in a zone no frame painted", async () => {
    let written = () => {};
    answer = () => new Promise((resolve) => (written = () => resolve({ kind: "unanswered" })));
    await moved(AT_CENTRE);
    expect(preview()).toEqual({ outlines: ["lead 61×17", "impl-2 61×35"], noRoom: null });
    move(AT_RIGHT);
    release(AT_RIGHT);
    await settle();
    expect(shapes).toEqual([["ws-1", "team-1", expect.objectContaining({ intent: { kind: "move", zones: ZONES_ASK, target: "pane-1", how: "right" }, asker: "divider" })]]);
    expect(gesture.held()).toBe(true);
    expect(preview()).toEqual({ outlines: ["lead 29×35", "impl-1 61×35", "impl-2 29×35"], noRoom: null });
    written();
    await settle();
    expect(preview()).toBeNull();
  });

  it.each([
    ["the tile moved", AT_SOURCE],
    ["a zone with no room", AT_LEFT],
    ["a zone that stays", AT_ABOVE],
  ])("calls off a move let go over %s: nothing asked, the picture and the hold gone", async (_, at) => {
    await moved(AT_RIGHT);
    release(at);
    await settle();
    expect(shapes).toEqual([]);
    expect(gesture.held()).toBe(false);
    expect(preview()).toBeNull();
    expect(chip()).toBeNull();
    expect(focus.getSnapshot()).toEqual({ paneId: null, version: 0 });
  });

  it.each<[string, ShapeResult, { paneId: string | null; version: number }]>([
    ["is written: the tile moved asks for it, though the selection stays", { kind: "done", outcome: { kind: "applied", step: { kind: "moved", pane: "pane-3" } } }, { paneId: "pane-3", version: 1 }],
    ["gets no answer: none asks", { kind: "unanswered" }, { paneId: null, version: 0 }],
  ])("gives the keyboard once a move's release %s", async (_, result, asked) => {
    answer = () => Promise.resolve(result);
    await moved(AT_CENTRE);
    release(AT_RIGHT);
    await settle();
    expect(focus.getSnapshot()).toEqual(asked);
  });

  it.each([
    ["returns the keyboard to the moved tile", "terminal"],
    ["keeps the pane chosen while it was waiting", "selection"],
    ["keeps the rename draft and focus", "rename"],
    ["keeps focus in a neighboring input", "Search"],
    ["keeps focus in a neighboring textarea", "Notes"],
    ["keeps focus in a neighboring editable region", "Message"],
  ] as const)("applies a late move after releasing the hold and %s", async (_, target) => {
    const commit = vi.fn();
    act(() => root.render(app(true, <PaneFields commit={commit} />)));
    const terminal = present(document.querySelector<HTMLTextAreaElement>('[aria-label="Terminal input"]'), "the terminal input");
    act(() => terminal.blur());
    const queue = deckQueue(deck);
    const hints = createHintChannel();
    let reply!: (result: AskAnswer) => void;
    const stage = createStageActions(queue.writes, hints, {
      ask: () => new Promise((resolve) => { reply = resolve; }),
    });
    let writing: Promise<ShapeResult> | undefined;
    writeShape = (...args) => (writing = stage.shape(...args));
    const frame = () => {
      const { workspaces, viewByWs } = deck.getSnapshot();
      return queue.frames.of(workspaces[0], viewByWs["ws-1"]);
    };
    try {
      await moved(AT_RIGHT);
      const before = present(frame(), "the frame before the move");
      vi.useFakeTimers();
      release(AT_RIGHT);

      await act(() => vi.advanceTimersByTimeAsync(5_100));
      expect(gesture.held()).toBe(false);
      expect(preview()).toBeNull();
      expect(focus.getSnapshot().version).toBe(0);

      if (target === "selection") {
        act(() => void deck.dispatch({ type: "selectPane", wsId: "ws-1", paneId: "pane-2" }));
      }

      let field: HTMLElement | undefined;
      let draft: HTMLInputElement | undefined;
      if (target === "rename") {
        act(() => present(document.querySelector("button"), "Rename pane").click());
        const rename = present(document.querySelector<HTMLInputElement>('[aria-label="Pane name"]'), "the rename field");
        act(() => {
          Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(rename, "unfinished");
          rename.dispatchEvent(new Event("input", { bubbles: true }));
        });
        field = rename;
        draft = rename;
      } else if (target !== "terminal" && target !== "selection") {
        field = present(document.querySelector<HTMLElement>(`[aria-label="${target}"]`), target);
        field.focus();
      }
      if (field) expect(document.activeElement).toBe(field);

      const outcome = { kind: "applied", step: { kind: "moved", pane: "pane-3" } } as const;
      queue.door.rev += 1;
      await act(async () => {
        reply({ kind: "answered", answered: { rev: queue.door.rev, outcome } });
        expect(await writing).toEqual({ kind: "done", outcome });
      });

      expect(present(frame(), "the frame after the move")).not.toBe(before);
      expect(deck.getSnapshot().viewByWs["ws-1"]?.select).toBe(target === "selection" ? "pane-2" : "pane-3");
      expect(commit).not.toHaveBeenCalled();
      expect(focus.getSnapshot()).toEqual(target === "terminal"
        ? { paneId: "pane-3", version: 1 }
        : { paneId: null, version: 0 });
      if (target === "terminal") expect(document.activeElement).toBe(terminal);
      if (field) expect(document.activeElement).toBe(field);
      if (draft) expect(draft.value).toBe("unfinished");
    } finally {
      stage.dispose();
      hints.dispose();
      queue.dispose();
    }
  });

  it("calls the move off on Escape, which reaches nothing past the window's capture — the terminal holding the keys included", async () => {
    const input = document.body.appendChild(document.createElement("textarea"));
    const typed: string[] = [];
    input.addEventListener("keydown", (event) => typed.push(event.key));
    act(() => input.focus());
    await moved(AT_RIGHT);
    act(() => void input.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
    expect(typed).toEqual([]);
    expect(gesture.held()).toBe(false);
    expect(preview()).toBeNull();
    expect(chip()).toBeNull();
    release(AT_RIGHT);
    await settle();
    expect(shapes).toEqual([]);
    act(() => void input.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
    expect(typed).toEqual(["Escape"]);
  });

  it.each([
    ["the window lost", () => window.dispatchEvent(new Event("blur"))],
    ["the window resized", () => window.dispatchEvent(new Event("resize"))],
    ["a context menu", () => window.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true }))],
    ["another team in front", () => deck.dispatch({ type: "closeTeam", wsId: "ws-1" })],
    ["the tile moved off the grid", () => deck.dispatch({ type: "toggleMinimize", wsId: "ws-1", paneId: "pane-3" })],
  ])("is called off by %s: nothing asked, the picture, the hold and the chip gone", async (_, end) => {
    await moved(AT_RIGHT);
    act(() => void end());
    expect(gesture.held()).toBe(false);
    expect(preview()).toBeNull();
    expect(chip()).toBeNull();
    release(AT_RIGHT);
    await settle();
    expect(shapes).toEqual([]);
  });

  it("goes on when the deck takes another tile off the grid", async () => {
    await moved(AT_RIGHT);
    act(() => void deck.dispatch({ type: "toggleMinimize", wsId: "ws-1", paneId: "pane-2" }));
    expect(gesture.held()).toBe(true);
  });

  it.each<[string, StageFrame | null]>([
    ["on a frame of one tile — a maximize, a team of one", { ask: ASK, frame: { ...SHOWN.frame, tiles: SHOWN.frame.tiles.filter((tile) => tile.pane === "pane-3") } }],
    ["off the frame", { ask: ASK, frame: { ...SHOWN.frame, tiles: SHOWN.frame.tiles.filter((tile) => tile.pane !== "pane-3") } }],
    ["at the cards level, where no frame is shown", null],
  ])("grabs nothing %s: the manager is not asked", (_, frame) => {
    shown = frame;
    act(() => root.render(app()));
    const start = vi.spyOn(drags, "start");
    press();
    move({ x: AT.clientX + 20, y: AT.clientY });
    expect(start).not.toHaveBeenCalled();
    expect(gesture.held()).toBe(false);
    expect(chip()).toBeNull();
  });

  it("hands the grid's box on to the grid it was given", () => {
    expect(handed).toEqual([grid()]);
  });

  it("calls the move off as the stage goes, and writes nothing after", async () => {
    await moved(AT_RIGHT);
    move(AT_CENTRE);
    act(() => root.render(app(false)));
    expect(gesture.held()).toBe(false);
    expect(asked.size).toBe(0);
  });
});
