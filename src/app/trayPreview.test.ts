import { afterEach, describe, expect, it, vi } from "vitest";
import { deckState, teamedWorkspace } from "../domain/deck/reducer.testSupport";
import type { arrangementFrame, AskAnswer } from "../ipc/arrangement";
import type { PaneId } from "../ipc/generated/lifecycle/PaneId";
import { log } from "../ipc/log";
import { createDeckStore } from "./deckStore";
import { deckQueue } from "./deckWrites.test-support";
import { createHintChannel } from "./hintChannel";
import { createStageActions } from "./stageActions";
import { frameDoor } from "./stageFrames.test-support";
import { createTrayPreview } from "./trayPreview";

/** One workspace, its team of three open, pane-2 and pane-3 minimized off
 * its grid: two chips on its tray. */
const DECK = deckState({
  workspaces: [teamedWorkspace("ws-1", ["pane-1", "pane-2", "pane-3"], "team-1")],
  activeId: "ws-1",
  viewByWs: { "ws-1": { teamOpen: "team-1", select: "pane-1", minimized: ["pane-2", "pane-3"] } },
});

/** The tiles the preview's door says change, on every frame it lays. */
const CHANGED: PaneId[] = ["pane-1", "pane-2"];

/** No answer from the arrangement's ask door: no shape is asked here. */
const UNANSWERED: AskAnswer = { kind: "fault", fault: { kind: "unreachable", error: "no app" } };

/** Past every promise and timer queued so far. */
const flush = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

const disposals: (() => void)[] = [];
afterEach(() => {
  for (const dispose of disposals.splice(0)) dispose();
  vi.restoreAllMocks();
});

/**
 * The frame door the preview is laid through: the test door of the page's
 * owners (frameDoor), each frame it lays saying the tiles of CHANGED change
 * — which ones do is the arrangement crate's to say, and its tests hold it.
 */
function previewDoor() {
  const frames = frameDoor();
  const door: typeof arrangementFrame = async (asks) => {
    const answer = await frames.door(asks);
    if (answer.kind === "fault") return answer;
    return { ...answer, framed: { ...answer.framed, frames: answer.framed.frames.map((frame) => ({ ...frame, changed: CHANGED })) } };
  };
  return { frames, door };
}

/**
 * A chip's preview over the real deck, asking the real stage's writer — its
 * one queue of writes and the real frames — what a show would make, laid
 * through the preview's door; the panes of the previews it showed, as its
 * listener heard them, in order.
 */
async function rig() {
  const store = createDeckStore(DECK);
  const queue = deckQueue(store);
  const hints = createHintChannel();
  const stage = createStageActions(queue.writes, hints, { ask: () => Promise.resolve(UNANSWERED) });
  const { frames, door } = previewDoor();
  const preview = createTrayPreview({ stage, door, deck: store });
  const heard: (string | null)[] = [];
  preview.subscribe(() => heard.push(preview.getSnapshot()?.pane ?? null));
  disposals.push(preview.dispose, queue.dispose, hints.dispose);
  await flush();
  return { store, stage, preview, door: frames, heard };
}

const panesOf = (preview: ReturnType<typeof createTrayPreview>) => preview.getSnapshot()?.frame.tiles.map((tile) => tile.pane);

describe("a chip's preview", () => {
  it("shows the frame a show of the chip's agent would lay: the show's view asked with the view it stands in now, the tiles that change with it", async () => {
    const deck = await rig();

    deck.preview.enter("ws-1", "pane-2");

    expect(deck.door.calls).toEqual([
      [
        {
          team: "team-1",
          members: ["pane-1", "pane-2", "pane-3"],
          view: { hidden: ["pane-3"], maximized: null },
          was: { hidden: ["pane-2", "pane-3"], maximized: null },
        },
      ],
    ]);
    await flush();
    expect(deck.preview.getSnapshot()).toEqual({
      workspaceId: "ws-1",
      pane: "pane-2",
      frame: expect.objectContaining({ tray: true, changed: CHANGED }),
    });
    expect(panesOf(deck.preview)).toEqual(["pane-1", "pane-2"]);
    expect(deck.heard).toEqual(["pane-2"]);
  });

  it("goes down when the pointer leaves the chip, and drops an answer that comes after", async () => {
    const deck = await rig();
    deck.preview.enter("ws-1", "pane-2");
    await flush();
    deck.preview.leave();
    expect(deck.preview.getSnapshot()).toBeNull();

    deck.door.hold();
    deck.preview.enter("ws-1", "pane-3");
    deck.preview.leave();
    deck.door.release();
    await flush();

    expect(deck.preview.getSnapshot()).toBeNull();
    expect(deck.heard).toEqual(["pane-2", null]);
  });

  it("drops the answer to a hover the next one followed: only the next one's frame is ever shown", async () => {
    const deck = await rig();
    deck.door.hold();
    deck.preview.enter("ws-1", "pane-2");
    deck.preview.enter("ws-1", "pane-3");
    deck.door.release();
    await flush();

    expect(deck.preview.getSnapshot()?.pane).toBe("pane-3");
    expect(panesOf(deck.preview)).toEqual(["pane-1", "pane-3"]);
    expect(deck.heard).toEqual(["pane-3"]);
  });

  it("stays over a write of the deck that leaves what the show would lay as it was — an agent's title, a name — and so does the answer on its way, the door not asked again", async () => {
    const deck = await rig();
    deck.preview.enter("ws-1", "pane-2");
    await flush();
    const shown = deck.preview.getSnapshot();

    deck.store.dispatch({ type: "setPaneAutoTitle", wsId: "ws-1", paneId: "pane-1", title: "✳ working" });
    deck.store.dispatch({ type: "renamePane", wsId: "ws-1", paneId: "pane-1", name: "lead" });
    expect(deck.preview.getSnapshot()).toBe(shown);

    deck.door.hold();
    deck.preview.enter("ws-1", "pane-3");
    deck.store.dispatch({ type: "setPaneAutoTitle", wsId: "ws-1", paneId: "pane-1", title: "✶ working" });
    deck.door.release();
    await flush();

    expect(deck.preview.getSnapshot()?.pane).toBe("pane-3");
    expect(deck.door.calls).toHaveLength(2);
    expect(deck.heard).toEqual(["pane-2", null, "pane-3"]);
  });

  it("asks anew once a write of the deck changes what the show would lay: the preview down, the answer on its way dropped, the new one shown", async () => {
    const deck = await rig();
    deck.preview.enter("ws-1", "pane-2");
    await flush();

    deck.door.hold();
    // Another chip clicked meanwhile: pane-3 shown, so pane-2's show would
    // lay another grid, from another one.
    expect(await deck.stage.show("ws-1", "pane-3")).toEqual({ kind: "done" });
    expect(deck.preview.getSnapshot()).toBeNull();
    deck.door.release();
    await flush();

    expect(deck.door.calls[deck.door.calls.length - 1]).toEqual([
      {
        team: "team-1",
        members: ["pane-1", "pane-2", "pane-3"],
        view: { hidden: [], maximized: null },
        was: { hidden: ["pane-2"], maximized: null },
      },
    ]);
    expect(deck.preview.getSnapshot()?.pane).toBe("pane-2");
    expect(panesOf(deck.preview)).toEqual(["pane-1", "pane-2", "pane-3"]);
    expect(deck.heard).toEqual(["pane-2", null, "pane-2"]);
  });

  it("shows nothing on the door's fault, and logs it", async () => {
    const warn = vi.spyOn(log, "warn").mockImplementation(() => {});
    const deck = await rig();
    deck.door.fail({ kind: "unreachable" });

    deck.preview.enter("ws-1", "pane-2");
    await flush();

    expect(deck.preview.getSnapshot()).toBeNull();
    expect(deck.heard).toEqual([]);
    expect(warn).toHaveBeenCalledWith("web:stage", expect.stringContaining("pane-2"));
  });

  it("keeps nothing: each hover of the same chip asks the door again", async () => {
    const deck = await rig();
    deck.preview.enter("ws-1", "pane-2");
    deck.preview.enter("ws-1", "pane-2");
    await flush();
    deck.preview.leave();
    deck.preview.enter("ws-1", "pane-2");
    await flush();

    expect(deck.door.calls).toHaveLength(3);
    expect(deck.preview.getSnapshot()?.pane).toBe("pane-2");
  });

  it("asks nothing for a pane the deck does not have", async () => {
    const deck = await rig();
    deck.preview.enter("ws-1", "pane-9");
    await flush();

    expect(deck.door.calls).toEqual([]);
    expect(deck.preview.getSnapshot()).toBeNull();
  });

  it("asks and shows nothing once the runtime is gone, not even an answer that was on its way", async () => {
    const deck = await rig();
    deck.door.hold();
    deck.preview.enter("ws-1", "pane-2");
    deck.preview.dispose();
    deck.door.release();
    await flush();
    deck.preview.enter("ws-1", "pane-3");
    deck.store.dispatch({ type: "renamePane", wsId: "ws-1", paneId: "pane-1", name: "lead" });
    await flush();

    expect(deck.door.calls).toHaveLength(1);
    expect(deck.preview.getSnapshot()).toBeNull();
    expect(deck.heard).toEqual([]);
  });
});
