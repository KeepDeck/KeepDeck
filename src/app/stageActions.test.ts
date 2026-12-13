import { afterEach, describe, expect, it, vi } from "vitest";
import type { DeckState, Workspace, WorkspaceView } from "../domain/deck";
import { deckState, team, teamedWorkspace } from "../domain/deck/reducer.testSupport";
import { createWorkspaceInstance } from "../domain/workspaceInstance";
import { log } from "../ipc/log";
import { createDeckStore, type DeckStore } from "./deckStore";
import { deckQueue } from "./deckWrites.test-support";
import { createHintChannel } from "./hintChannel";
import { createStageActions, type StageActions, type StageOutcome } from "./stageActions";

/** One workspace: team-1 of pane-1 and pane-2, open; team-2 of pane-3,
 * parked. */
const WORKSPACE: Workspace = {
  id: "ws-1",
  instance: createWorkspaceInstance(),
  name: "ws-1",
  cwd: "/tmp",
  worktreeBaseDir: null,
  teams: [team("team-1"), team("team-2")],
  panes: [
    { id: "pane-1", agentType: "claude", team: { teamId: "team-1", role: "lead", roleId: null } },
    { id: "pane-2", agentType: "claude", team: { teamId: "team-1", role: "impl-1", roleId: null } },
    { id: "pane-3", agentType: "claude", team: { teamId: "team-2", role: "lead", roleId: null }, idle: { reason: "parked" } },
  ],
};

const deckWith = (view: WorkspaceView = {}): DeckState =>
  deckState({ workspaces: [WORKSPACE], activeId: "ws-1", viewByWs: { "ws-1": { teamOpen: "team-1", ...view } } });

/** Past every promise and timer queued so far. */
const flush = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

const disposals: (() => void)[] = [];
afterEach(() => {
  for (const dispose of disposals.splice(0)) dispose();
  vi.restoreAllMocks();
});

/** The stage's writer over the real deck, its one queue of writes and the
 * real frames, through a test frame door, saying its faults in the real hint
 * channel; the first fill given its turn. */
async function rig(state: DeckState) {
  const store = createDeckStore(state);
  const queue = deckQueue(store);
  const hints = createHintChannel();
  disposals.push(queue.dispose, hints.dispose);
  await flush();
  return { store, hints, stage: createStageActions(queue.writes, hints), ...queue };
}

const viewOf = (store: DeckStore) => store.getSnapshot().viewByWs["ws-1"];

const DONE: StageOutcome = { kind: "done" };

describe("the stage's writer", () => {
  it("writes each action through the queue, the frame of the deck it makes already in at the write", async () => {
    // Each act moves the open team's frame — but leaving the team, after
    // which no frame is shown.
    const deck = await rig(deckWith({ suspendedTray: ["pane-2", "pane-3"] }));
    const acts: [string, (stage: StageActions) => Promise<StageOutcome>, WorkspaceView][] = [
      ["shown from the tray", (stage) => stage.show("ws-1", "pane-2"), { teamOpen: "team-1", select: "pane-2", suspendedTray: ["pane-3"] }],
      ["maximize", (stage) => stage.flipMaximized("ws-1", "pane-2"), { teamOpen: "team-1", select: "pane-2", suspendedTray: ["pane-3"], focus: ["pane-2"] }],
      ["minimize", (stage) => stage.flipMinimized("ws-1", "pane-1"), { teamOpen: "team-1", select: "pane-2", suspendedTray: ["pane-3"], focus: ["pane-2"], minimized: ["pane-1"] }],
      ["leave the team", (stage) => stage.leaveTeam("ws-1"), { suspendedTray: ["pane-3"], focus: ["pane-2"], minimized: ["pane-1"] }],
      ["enter another", (stage) => stage.enterTeam("ws-1", "team-2"), { teamOpen: "team-2", suspendedTray: ["pane-3"], focus: ["pane-2"], minimized: ["pane-1"] }],
      ["wake", (stage) => stage.wakePanes("ws-1", ["pane-3"]), { teamOpen: "team-2", focus: ["pane-2"], minimized: ["pane-1"] }],
    ];
    for (const [name, act, view] of acts) {
      expect(await act(deck.stage), name).toEqual(DONE);
      expect(viewOf(deck.store), name).toEqual(view);
    }
    expect(deck.store.getSnapshot().workspaces[0].panes[2].idle).toMatchObject({ reason: "waking" });
    // A listener of the store's found the frame of every deck written.
    expect(deck.unframed).toEqual([]);
  });

  it("says nothing in the hint channel of an action written", async () => {
    const deck = await rig(deckWith());
    expect(await deck.stage.flipMinimized("ws-1", "pane-1")).toEqual(DONE);
    expect(deck.hints.current()).toBeNull();
  });

  it("writes nothing on the frames' fault: the view as it was, the action failed, its code logged and said in the hint channel", async () => {
    const warn = vi.spyOn(log, "warn");
    const deck = await rig(deckWith());
    const before = deck.store.getSnapshot();
    deck.door.fail({ kind: "refused", why: { kind: "noChrome" } });
    expect(await deck.stage.flipMinimized("ws-1", "pane-1")).toEqual({ kind: "failed", fault: { kind: "refused", why: { kind: "noChrome" } } });
    expect(deck.store.getSnapshot()).toBe(before);
    expect(warn).toHaveBeenCalledWith("web:stage", expect.stringContaining('"noChrome"'));
    expect(deck.hints.current()).toEqual({ kind: "stageFailed", fault: { kind: "refused", why: { kind: "noChrome" } } });
    // The queue goes on.
    expect(await deck.stage.flipMinimized("ws-1", "pane-1")).toEqual(DONE);
    expect(viewOf(deck.store)?.minimized).toEqual(["pane-1"]);
  });

  it("answers gone once the runtime is gone, writing nothing: the action waiting for its frame and one after it", async () => {
    const deck = await rig(deckWith());
    const before = deck.store.getSnapshot();
    deck.door.hold();
    const waiting = deck.stage.flipMinimized("ws-1", "pane-1");
    const after = deck.stage.enterTeam("ws-1", "team-2");
    await flush();
    deck.dispose();
    deck.door.release();
    // Answered, not thrown: a caller that fires and forgets is left no
    // rejection nobody handles.
    expect(await waiting).toEqual({ kind: "gone" });
    expect(await after).toEqual({ kind: "gone" });
    expect(deck.store.getSnapshot()).toBe(before);
    // Nothing was kept back: the runtime went, and the channel says nothing.
    expect(deck.hints.current()).toBeNull();
  });

  it("reveals a pane as one write: the frame of the deck it makes prepared once, asked once, and in when it is written", async () => {
    // pane-3 is on team-2, which is not open, and minimized there: the
    // reveal opens its team and takes the marker off — two steps, one write.
    const deck = await rig(deckWith({ minimized: ["pane-3"] }));
    const prepare = vi.spyOn(deck.frames, "prepare");
    const asked = deck.door.calls.length;

    expect(await deck.stage.reveal("ws-1", "pane-3")).toEqual(DONE);

    expect(viewOf(deck.store)).toEqual({ teamOpen: "team-2", select: "pane-3" });
    expect(prepare).toHaveBeenCalledOnce();
    expect(deck.frames.filled()).toBe(true);
    // No listener of the store's heard of the deck between the two steps —
    // team-2 open, pane-3 still minimized — whose frame nobody prepared, and
    // the door was asked for the revealed deck's frame alone.
    expect(deck.unframed).toEqual([]);
    expect(deck.door.calls.slice(asked)).toEqual([[expect.objectContaining({ team: "team-2", view: { hidden: [], maximized: null } })]]);
  });

  it("shows a pane minimized under a maximize in the maximize, as one write: the frame of the deck it makes in when it is written", async () => {
    // pane-1 maximized over pane-3, pane-2 minimized: the show takes the
    // marker off and hands the maximize over — two steps, one write.
    const deck = await rig(
      deckState({
        workspaces: [teamedWorkspace("ws-1", ["pane-1", "pane-2", "pane-3"])],
        activeId: "ws-1",
        viewByWs: { "ws-1": { teamOpen: "team-1", select: "pane-1", focus: ["pane-1"], minimized: ["pane-2"] } },
      }),
    );
    const asked = deck.door.calls.length;

    expect(await deck.stage.show("ws-1", "pane-2")).toEqual(DONE);

    expect(viewOf(deck.store)).toEqual({ teamOpen: "team-1", select: "pane-2", focus: ["pane-2"] });
    expect(deck.unframed).toEqual([]);
    expect(deck.door.calls.slice(asked)).toEqual([[expect.objectContaining({ team: "team-1", view: { hidden: [], maximized: "pane-2" } })]]);
  });
});
