// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { deckState, teamedWorkspace } from "../domain/deck/reducer.testSupport";
import type { StageFrame } from "../presentation/stage/frameKey";
import { createDeckStore, type DeckStore } from "./deckStore";
import { AppRuntimeProvider } from "./runtimeContext";
import { createStageFrames, type StageFrames } from "./stageFrames";
import { frameDoor, type FrameDoor } from "./stageFrames.test-support";
import { useStageFrame } from "./useStageFrame";

/** The deck as it was saved: one workspace, its team of two open. */
const SAVED = deckState({
  workspaces: [teamedWorkspace("ws-1", ["pane-1", "pane-2"], "team-1")],
  activeId: "ws-1",
  viewByWs: { "ws-1": { teamOpen: "team-1" } },
});

/** Past every promise and timer queued so far. */
const flush = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

describe("useStageFrame", () => {
  let host: HTMLElement;
  let root: Root;
  let store: DeckStore;
  let door: FrameDoor;
  let frames: StageFrames;
  /** What the stage was told on its last render: whether it shows. */
  let shows: boolean | null;
  /** The frame the stage read on its last render for the deck's first
   *  workspace, as the deck stood then. */
  let frame: StageFrame | null;

  function Stage({ ready }: { ready: boolean }) {
    const read = useStageFrame(ready);
    shows = read.shows;
    const deck = store.getSnapshot();
    const ws = deck.workspaces[0];
    frame = ws === undefined ? null : read.of(ws, deck.viewByWs[ws.id]);
    return null;
  }

  const render = (ready: boolean) =>
    act(() =>
      root.render(createElement(AppRuntimeProvider, { runtime: { stageFrames: frames } }, createElement(Stage, { ready }))),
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
    await flush();
  });

  afterEach(() => {
    act(() => root.unmount());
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
    act(() => store.dispatch({ type: "toggleMinimize", wsId: "ws-1", paneId: "pane-2" }));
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
    act(() => store.dispatch({ type: "toggleMinimize", wsId: "ws-1", paneId: "pane-2" }));
    render(true);
    expect(frame).toBeNull();

    await act(async () => {
      door.release();
      await flush();
    });
    expect(frame?.ask.view.hidden).toEqual(["pane-2"]);
  });
});
