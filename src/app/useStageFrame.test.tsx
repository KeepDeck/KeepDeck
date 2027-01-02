// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { deckState, teamedProject } from "../domain/deck/reducer.testSupport";
import type { StageFrame } from "../presentation/stage/frameKey";
import { createDeckStore, type DeckStore } from "./deckStore";
import { AppRuntimeProvider } from "./runtimeContext";
import { createStageFrames, type StageFrames } from "./stageFrames";
import { frameDoor, type FrameDoor } from "./stageFrames.test-support";
import { createStageGesture, type StageGesture } from "./stageGesture";
import { PRESS, trackDoor, zonesDoor } from "./stageGesture.test-support";
import { createStageMeasure } from "./stageMeasure";
import { useStageFrame } from "./useStageFrame";

/** The deck as it was saved: one project, its team of two open. */
const SAVED = deckState({
  projects: [teamedProject("ws-1", ["pane-1", "pane-2"], "team-1")],
  activeId: "ws-1",
  viewByProject: { "ws-1": { teamOpen: "team-1" } },
});

/** Past every promise and timer queued so far. */
const flush = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

describe("useStageFrame", () => {
  let host: HTMLElement;
  let root: Root;
  let store: DeckStore;
  let door: FrameDoor;
  let frames: StageFrames;
  let gesture: StageGesture;
  /** What the stage was told on its last render: whether it shows. */
  let shows: boolean | null;
  /** The frame the stage read on its last render for the deck's first
   *  project, as the deck stood then. */
  let frame: StageFrame | null;

  function Stage({ ready }: { ready: boolean }) {
    const read = useStageFrame(ready);
    shows = read.shows;
    const deck = store.getSnapshot();
    const project = deck.projects[0];
    frame = project === undefined ? null : read.of(project, deck.viewByProject[project.id]);
    return null;
  }

  const render = (ready: boolean) =>
    act(() =>
      root.render(createElement(AppRuntimeProvider, { runtime: { stageFrames: frames, stageGesture: gesture } }, createElement(Stage, { ready }))),
    );

  beforeEach(async () => {
    shows = null;
    frame = null;
    host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
    // The page starts on the empty deck, its machine's gate open: the deck
    // is loaded and hydrated past the writers later, as deckPersistence does.
    store = createDeckStore();
    door = frameDoor();
    frames = createStageFrames({ deck: store, door: door.door, feed: { taken: () => Promise.resolve(), subscribe: () => () => {} } });
    frames.start();
    // A divider's gesture over doors of its own, on a stage measured: its
    // track and frames answered at once.
    const measure = createStageMeasure();
    measure.set({ area: { width: 1200, height: 800 }, n: null });
    gesture = createStageGesture({ track: trackDoor().door, frame: frameDoor().door, zones: zonesDoor().door, stage: { shape: () => new Promise(() => {}) }, measure });
    await flush();
  });

  afterEach(() => {
    act(() => root.unmount());
    gesture.dispose();
    frames.dispose();
    document.body.innerHTML = "";
  });

  it("shows no stage before the deck is loaded, nor on the loaded deck until its frames are in, and shows it once they are", async () => {
    render(false);
    expect(shows).toBe(false);

    door.hold();
    store.dispatch({ type: "hydrate", state: SAVED });
    render(true);
    expect(frames.filled()).toBe(false);
    expect(shows).toBe(false);

    await act(async () => {
      door.release();
      await flush();
    });
    expect(frames.filled()).toBe(true);
    expect(shows).toBe(true);
  });

  it("keeps the stage once it showed, through a deck whose frame is not in", async () => {
    store.dispatch({ type: "hydrate", state: SAVED });
    await flush();
    render(true);
    expect(shows).toBe(true);

    door.hold();
    act(() => store.dispatch({ type: "toggleMinimize", projectId: "ws-1", paneId: "pane-2" }));
    expect(frames.filled()).toBe(false);
    render(true);
    expect(shows).toBe(true);
  });

  it("reads the frames again on each change of them: a frame laid in after the stage showed reaches the stage", async () => {
    store.dispatch({ type: "hydrate", state: SAVED });
    await flush();
    render(true);
    expect(shows).toBe(true);

    door.hold();
    act(() => store.dispatch({ type: "toggleMinimize", projectId: "ws-1", paneId: "pane-2" }));
    render(true);
    expect(frame).toBeNull();

    await act(async () => {
      door.release();
      await flush();
    });
    expect(frame?.ask.view.hidden).toEqual(["pane-2"]);
  });

  it("reads the press's picture of a divider's gesture in place of the project's frame while one is pinned, and the frame again once it goes", async () => {
    store.dispatch({ type: "hydrate", state: SAVED });
    await flush();
    render(true);
    const laid = frame;
    expect(laid).not.toBeNull();

    await act(async () => {
      gesture.start(PRESS);
      await flush();
    });
    expect(gesture.getSnapshot()).not.toBeNull();
    expect(frame).toBe(gesture.getSnapshot());

    act(() => gesture.cancel());
    expect(frame).toBe(laid);
  });
});
