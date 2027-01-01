import { afterEach, describe, expect, it, vi } from "vitest";
import type { DeckState, Workspace, WorkspaceView } from "../domain/deck";
import { deckState, team, teamedWorkspace } from "../domain/deck/reducer.testSupport";
import { createWorkspaceInstance } from "../domain/workspaceInstance";
import { log } from "../ipc/log";
import type { AskAnswer } from "../ipc/arrangement";
import type { Intent } from "../ipc/generated/arrangement/Intent";
import type { UndoKind } from "../ipc/generated/arrangement/UndoKind";
import type { Outcome } from "../ipc/generated/arrangement/Outcome";
import { hintView, type Plaque } from "../presentation/hints";
import type { ShapeAsk } from "../presentation/stage/afterShape";
import { createDeckStore, type DeckStore } from "./deckStore";
import { deckQueue } from "./deckWrites.test-support";
import { createHintChannel } from "./hintChannel";
import { createStageActions, type MinimizeOutcome, type StageActions, type StageOutcome } from "./stageActions";

/** One workspace: team-1 of pane-1 and pane-2, open; team-2 of pane-3,
 * parked. */
const WORKSPACE: Workspace = {
  id: "ws-1",
  instance: createWorkspaceInstance(),
  name: "ws-1",
  folders: [{ id: "root", path: "/tmp" }],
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
  vi.useRealTimers();
});

/** No answer from the arrangement's ask door. */
const UNANSWERED: AskAnswer = { kind: "fault", fault: { kind: "unreachable", error: "no app" } };

/** The arrangement's ask door, as a test of the stage's writer holds it:
 * the asks, in the order asked, each answered with the next answer set —
 * none, with none set. */
function askDoor() {
  const asked: [string, Intent][] = [];
  const answers: (AskAnswer | Promise<AskAnswer>)[] = [];
  return {
    door: {
      ask: (team: string, intent: Intent) => {
        asked.push([team, intent]);
        return Promise.resolve(answers.shift() ?? UNANSWERED);
      },
    },
    asked,
    holdAnswer() {
      let release!: (rev: number, outcome: Outcome) => void;
      answers.push(new Promise((resolve) => {
        release = (rev, outcome) => resolve({ kind: "answered", answered: { rev, outcome } });
      }));
      return release;
    },
    /** Answer the next ask with `outcome`, given at the machine's state `rev`. */
    answer(rev: number, outcome: Outcome) {
      answers.push({ kind: "answered", answered: { rev, outcome } });
    },
  };
}

/** The stage's writer over the real deck, its one queue of writes and the
 * real frames, through a test frame door, asking a team's shape through a
 * test ask door, saying its faults in the real hint channel; the first fill
 * given its turn. */
async function rig(state: DeckState) {
  const store = createDeckStore(state);
  const queue = deckQueue(store);
  const hints = createHintChannel();
  const ask = askDoor();
  disposals.push(queue.dispose, hints.dispose);
  await flush();
  const stage = createStageActions(queue.writes, hints, ask.door);
  disposals.push(stage.dispose);
  return {
    store,
    hints,
    asked: ask.asked,
    holdAnswer: ask.holdAnswer,
    /** The machine's state moves on to `rev`, and the next ask is answered
     * `outcome` in it: the frame door lays its frames on it from now on. */
    answer(rev: number, outcome: Outcome) {
      queue.door.rev = rev;
      ask.answer(rev, outcome);
    },
    stage,
    ...queue,
  };
}

const viewOf = (store: DeckStore) => store.getSnapshot().viewByWs["ws-1"];

const DONE: StageOutcome = { kind: "done" };

const track = {
  frame: { team: "team-1", members: ["pane-1", "pane-2"], view: { hidden: [], maximized: null } },
  area: { width: 1440, height: 860 },
  between: { before: "pane-1", after: "pane-2" },
  alone: false,
};
const resize: ShapeAsk = { intent: { kind: "resize", track, by: 100 }, asker: "divider" };

describe("the stage's writer", () => {
  it("writes each action through the queue, the frame of the deck it makes already in at the write", async () => {
    // Each act moves the open team's frame — but leaving the team, after
    // which no frame is shown.
    const deck = await rig(deckWith({ suspendedTray: ["pane-2", "pane-3"] }));
    const acts: [string, (stage: StageActions) => Promise<MinimizeOutcome>, WorkspaceView][] = [
      ["shown from the tray", (stage) => stage.show("ws-1", "pane-2"), { teamOpen: "team-1", select: "pane-2", suspendedTray: ["pane-3"] }],
      ["maximize", (stage) => stage.flipMaximized("ws-1", "pane-2"), { teamOpen: "team-1", select: "pane-2", suspendedTray: ["pane-3"], focus: ["pane-2"] }],
      ["minimize", (stage) => stage.minimize("ws-1", "pane-1"), { teamOpen: "team-1", select: "pane-2", suspendedTray: ["pane-3"], focus: ["pane-2"], minimized: ["pane-1"] }],
      ["leave the team", (stage) => stage.leaveTeam("ws-1"), { suspendedTray: ["pane-3"], focus: ["pane-2"], minimized: ["pane-1"] }],
      ["enter another", (stage) => stage.enterTeam("ws-1", "team-2"), { teamOpen: "team-2", suspendedTray: ["pane-3"], focus: ["pane-2"], minimized: ["pane-1"] }],
    ];
    for (const [name, act, view] of acts) {
      expect(await act(deck.stage), name).toEqual(DONE);
      expect(viewOf(deck.store), name).toEqual(view);
    }
    // A listener of the store's found the frame of every deck written.
    expect(deck.unframed).toEqual([]);
  });

  it("says nothing in the hint channel of an action written", async () => {
    const deck = await rig(deckWith());
    expect(await deck.stage.minimize("ws-1", "pane-1")).toEqual(DONE);
    expect(deck.hints.current()).toBeNull();
  });

  it("writes nothing on the frames' fault: the view as it was, the action failed, its code logged and said in the hint channel", async () => {
    const warn = vi.spyOn(log, "warn");
    const deck = await rig(deckWith());
    const before = deck.store.getSnapshot();
    deck.door.fail({ kind: "refused", why: { kind: "noChrome" } });
    expect(await deck.stage.minimize("ws-1", "pane-1")).toEqual({ kind: "failed", fault: { kind: "refused", why: { kind: "noChrome" } } });
    expect(deck.store.getSnapshot()).toBe(before);
    expect(warn).toHaveBeenCalledWith("web:stage", expect.stringContaining('"noChrome"'));
    expect(deck.hints.current()).toEqual({ kind: "stageFailed", fault: { kind: "refused", why: { kind: "noChrome" } } });
    // The queue goes on.
    expect(await deck.stage.minimize("ws-1", "pane-1")).toEqual(DONE);
    expect(viewOf(deck.store)?.minimized).toEqual(["pane-1"]);
  });

  it("answers gone once the runtime is gone, writing nothing: the action waiting for its frame and one after it", async () => {
    const deck = await rig(deckWith());
    const before = deck.store.getSnapshot();
    deck.door.hold();
    const waiting = deck.stage.minimize("ws-1", "pane-1");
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

  it("refuses to minimize the last on its grid at once — nothing written, no frame asked — and says the refusal in the hint channel", async () => {
    // pane-2 minimized: pane-1 is the last on team-1's grid. The frame door
    // held: a minimize that waited for a frame would not be answered.
    const deck = await rig(deckWith({ minimized: ["pane-2"] }));
    const before = deck.store.getSnapshot();
    const revision = deck.store.revision();
    const asked = deck.door.calls.length;
    deck.door.hold();
    let answered: MinimizeOutcome | null = null;
    void deck.stage.minimize("ws-1", "pane-1").then((outcome) => {
      answered = outcome;
    });
    await flush();

    expect(answered).toEqual({ kind: "refused", refusal: { kind: "lastVisible" } });
    expect(deck.store.getSnapshot()).toBe(before);
    expect(deck.store.revision()).toBe(revision);
    expect(deck.door.calls).toHaveLength(asked);
    expect(deck.hints.current()).toEqual({ kind: "minimizeRefused", refusal: { kind: "lastVisible" } });
    deck.door.release();
  });

  it.each<[string, (stage: StageActions) => Promise<StageOutcome>]>([
    ["show", (stage) => stage.show("ws-1", "pane-2")],
    ["reveal", (stage) => stage.reveal("ws-1", "pane-2")],
  ])("puts a pane in front of the person by a %s as one write: its workspace on screen and the pane selected, at one revision, its frame in", async (_, bring) => {
    // ws-2 on screen in front of ws-1, whose pane-2 stands on the open grid
    // unselected: nothing of it is hidden, so only the selection moves.
    const deck = await rig(
      deckState({
        workspaces: [WORKSPACE, teamedWorkspace("ws-2", ["pane-9"], "team-9")],
        activeId: "ws-2",
        viewByWs: { "ws-1": { teamOpen: "team-1", select: "pane-1" } },
      }),
    );
    const revision = deck.store.revision();
    const heard: string[] = [];
    disposals.push(deck.store.subscribe(() => heard.push(deck.store.getSnapshot().activeId)));

    expect(await bring(deck.stage)).toEqual(DONE);

    expect(deck.store.revision()).toBe(revision + 1);
    expect(heard).toEqual(["ws-1"]);
    expect(viewOf(deck.store)).toEqual({ teamOpen: "team-1", select: "pane-2" });
    expect(deck.unframed).toEqual([]);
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
    // pane-1 maximized over pane-3, pane-2 minimized: the show hands the
    // maximize over and keeps the marker — on loan to it — and selects it,
    // in one write.
    const deck = await rig(
      deckState({
        workspaces: [teamedWorkspace("ws-1", ["pane-1", "pane-2", "pane-3"])],
        activeId: "ws-1",
        viewByWs: { "ws-1": { teamOpen: "team-1", select: "pane-1", focus: ["pane-1"], minimized: ["pane-2"] } },
      }),
    );
    const asked = deck.door.calls.length;

    expect(await deck.stage.show("ws-1", "pane-2")).toEqual(DONE);

    expect(viewOf(deck.store)).toEqual({ teamOpen: "team-1", select: "pane-2", focus: ["pane-2"], minimized: ["pane-2"] });
    expect(deck.unframed).toEqual([]);
    expect(deck.door.calls.slice(asked)).toEqual([[expect.objectContaining({ team: "team-1", view: { hidden: [], maximized: "pane-2" } })]]);
  });
});

describe("a member on loan to a maximize, from the stage's writer", () => {
  /** team-1 of pane-1..3, open: pane-2 minimized, yet on loan to the
   * maximize — shown into it — and selected. */
  const onLoan = () =>
    deckState({
      workspaces: [teamedWorkspace("ws-1", ["pane-1", "pane-2", "pane-3"])],
      activeId: "ws-1",
      viewByWs: { "ws-1": { teamOpen: "team-1", select: "pane-2", focus: ["pane-2"], minimized: ["pane-2"] } },
    });

  it("keeps it on the stage as one write: its reason off, the maximize as it is", async () => {
    const deck = await rig(onLoan());

    expect(await deck.stage.keep("ws-1", "pane-2")).toEqual(DONE);

    expect(viewOf(deck.store)).toEqual({ teamOpen: "team-1", select: "pane-2", focus: ["pane-2"] });
    expect(deck.unframed).toEqual([]);
  });

  it("keeps nothing of a member on no loan", async () => {
    const deck = await rig(onLoan());
    const before = deck.store.getSnapshot();

    expect(await deck.stage.keep("ws-1", "pane-1")).toEqual(DONE);

    expect(deck.store.getSnapshot()).toBe(before);
  });

  it("keeps the selected pane on the grid when Focus ends its maximize and it already owns the wide tile", async () => {
    const deck = await rig(onLoan());
    deck.answer(1, { kind: "unchanged", lead: "pane-2" });

    await deck.stage.shape("ws-1", "team-1", { asker: "crumb", intent: { kind: "leadOthers", selected: "pane-2" } });

    expect(viewOf(deck.store)).toEqual({ teamOpen: "team-1", select: "pane-2" });
    expect(deck.unframed).toEqual([]);
  });

  it("ends its loan with the maximize: back on the shelf for its reason, the selection on the first member on the grid", async () => {
    const deck = await rig(onLoan());
    const asked = deck.door.calls.length;

    expect(await deck.stage.flipMaximized("ws-1", "pane-2")).toEqual(DONE);

    expect(viewOf(deck.store)).toEqual({ teamOpen: "team-1", select: "pane-1", minimized: ["pane-2"] });
    expect(deck.unframed).toEqual([]);
    expect(deck.door.calls.slice(asked)).toEqual([[expect.objectContaining({ team: "team-1", view: { hidden: ["pane-2"], maximized: null } })]]);
  });
});

describe("a team's shape, from the stage's writer", () => {
  /** team-1's frame as the stage shows it now. */
  const shownFrame = (deck: Awaited<ReturnType<typeof rig>>) => {
    const state = deck.store.getSnapshot();
    return deck.frames.of(state.workspaces[0], state.viewByWs["ws-1"]);
  };

  it("asks the machine, and once it applied the shape has the team's frame of that state in before it answers — the view unchanged", async () => {
    const deck = await rig(deckWith());
    const before = deck.store.getSnapshot();
    const laid = shownFrame(deck);
    const asked = deck.door.calls.length;
    // The machine's state moves on with the shape: its frames are laid on it.
    deck.answer(2, { kind: "applied", step: { kind: "leadOthers", lead: "pane-1" } });

    expect(await deck.stage.shape("ws-1", "team-1", { intent: { kind: "leadOthers" }, asker: "crumb" })).toEqual({
      kind: "done",
      outcome: { kind: "applied", step: { kind: "leadOthers", lead: "pane-1" } },
    });

    expect(deck.asked).toEqual([["team-1", { kind: "leadOthers" }]]);
    // Nothing of the view moves, yet the frame of the same key is asked
    // again — the one held was laid on the state before the shape — and the
    // new one is in.
    expect(deck.store.getSnapshot()).toBe(before);
    expect(deck.door.calls.slice(asked)).toEqual([[expect.objectContaining({ team: "team-1", view: { hidden: [], maximized: null } })]]);
    expect(shownFrame(deck)).not.toBe(laid);
    expect(await deck.frames.prepare(before, { team: "team-1", rev: 2 })).toEqual({ kind: "ready" });
    expect(deck.door.calls).toHaveLength(asked + 1);
    // The plaque: what Undo takes back, of the team the shape was asked of.
    expect(deck.hints.current()).toEqual({ kind: "shaped", workspaceId: "ws-1", team: "team-1", step: { kind: "leadOthers", lead: "pane-1" } });
  });

  it("writes the view after the outcome once the frame of the new shape is in: the maximize ended, its frame of the shape's state asked before the write", async () => {
    // Even, then maximized: the frame of the grid without the maximize is
    // held from before the shape.
    const deck = await rig(deckWith());
    expect(await deck.stage.flipMaximized("ws-1", "pane-1")).toEqual(DONE);
    const asked = deck.door.calls.length;
    const atWrite: unknown[] = [];
    const hintAtWrite: unknown[] = [];
    disposals.push(
      deck.store.subscribe(() => {
        atWrite.push(deck.door.calls.slice(asked));
        hintAtWrite.push(deck.hints.current());
      }),
    );
    deck.answer(2, { kind: "applied", step: { kind: "evenGrid" } });

    expect(await deck.stage.shape("ws-1", "team-1", { intent: { kind: "evenGrid" }, asker: "crumb" })).toEqual({
      kind: "done",
      outcome: { kind: "applied", step: { kind: "evenGrid" } },
    });

    expect(viewOf(deck.store)).toEqual({ teamOpen: "team-1" });
    // At the write, the frame of the grid it shows had been asked again, of
    // the shape's state.
    expect(atWrite).toEqual([[[expect.objectContaining({ team: "team-1", view: { hidden: [], maximized: null } })]]]);
    expect(deck.unframed).toEqual([]);
    // The plaque goes up after the write, not before it.
    expect(hintAtWrite).toEqual([null]);
    expect(deck.hints.current()).toEqual({ kind: "shaped", workspaceId: "ws-1", team: "team-1", step: { kind: "evenGrid" } });
  });

  it("writes the view after an unchanged shape and after an Undo too, and opens the team its card asked for", async () => {
    const deck = await rig(deckWith({ focus: ["pane-2"] }));
    deck.answer(1, { kind: "unchanged" });
    expect(await deck.stage.shape("ws-1", "team-1", { intent: { kind: "leadOthers" }, asker: "crumb" })).toEqual({ kind: "done", outcome: { kind: "unchanged" } });
    expect(viewOf(deck.store)).toEqual({ teamOpen: "team-1" });
    // Nothing changed, nothing to undo: no plaque.
    expect(deck.hints.current()).toBeNull();

    expect(await deck.stage.minimize("ws-1", "pane-1")).toEqual(DONE);
    deck.answer(2, { kind: "visibility", attempt: 9, change: "show", panes: ["pane-1"] });
    deck.answer(2, { kind: "undone", unhide: ["pane-1"] });
    expect(await deck.stage.shape("ws-1", "team-1", { intent: { kind: "undo" }, asker: "crumb" })).toEqual({ kind: "done", outcome: { kind: "undone", unhide: ["pane-1"] } });
    expect(viewOf(deck.store)).toEqual({ teamOpen: "team-1" });
    // Taken back: no plaque.
    expect(deck.hints.current()).toBeNull();

    // A card is asked from the cards level.
    expect(await deck.stage.leaveTeam("ws-1")).toEqual(DONE);
    deck.answer(4, { kind: "applied", step: { kind: "evenGrid" } });
    expect((await deck.stage.shape("ws-1", "team-2", { intent: { kind: "evenGrid" }, asker: "card" })).kind).toBe("done");
    expect(viewOf(deck.store)?.teamOpen).toBe("team-2");
    expect(deck.unframed).toEqual([]);
    expect(deck.hints.current()).toEqual({ kind: "shaped", workspaceId: "ws-1", team: "team-2", step: { kind: "evenGrid" } });
  });

  it("opens no team over a rename started on the cards while its card's answer was on the way — the rest written; one started before the ask stops nothing", async () => {
    const deck = await rig(deckWith({ teamOpen: undefined }));
    deck.answer(2, { kind: "applied", step: { kind: "evenGrid" } });
    const shaped = deck.stage.shape("ws-1", "team-2", { intent: { kind: "evenGrid" }, asker: "card" });
    deck.stage.renameStarted("ws-1");
    expect((await shaped).kind).toBe("done");
    expect(viewOf(deck.store)?.teamOpen).toBeUndefined();
    expect(deck.unframed).toEqual([]);
    expect(deck.hints.current()).toEqual({ kind: "shaped", workspaceId: "ws-1", team: "team-2", step: { kind: "evenGrid" } });

    // The rename done with, the next item its card asks opens the team; so
    // does one asked while another workspace's cards start a rename.
    deck.answer(3, { kind: "unchanged" });
    const next = deck.stage.shape("ws-1", "team-2", { intent: { kind: "evenGrid" }, asker: "card" });
    deck.stage.renameStarted("ws-2");
    expect((await next).kind).toBe("done");
    expect(viewOf(deck.store)?.teamOpen).toBe("team-2");
  });

  it("opens no team over a rename started while the frame of the view it planned was on the way: planned anew, without the team", async () => {
    const deck = await rig(deckWith({ teamOpen: undefined }));
    deck.answer(2, { kind: "applied", step: { kind: "evenGrid" } });
    deck.door.hold();
    const asked = deck.door.calls.length;
    const shaped = deck.stage.shape("ws-1", "team-2", { intent: { kind: "evenGrid" }, asker: "card" });
    await flush();
    // Planned with team-2 open: its frame asked, the deck not yet written.
    expect(deck.door.calls.length).toBeGreaterThan(asked);
    expect(viewOf(deck.store)?.teamOpen).toBeUndefined();

    deck.stage.renameStarted("ws-1");
    deck.door.release();
    expect((await shaped).kind).toBe("done");
    expect(viewOf(deck.store)?.teamOpen).toBeUndefined();
    expect(deck.unframed).toEqual([]);
  });

  it("opens no team the clicks of a double click on its card asked behind a write still waiting, once the rename it started came first", async () => {
    const deck = await rig(deckWith({ teamOpen: undefined }));
    deck.answer(2, { kind: "applied", step: { kind: "evenGrid" } });
    deck.door.hold();
    const shaped = deck.stage.shape("ws-1", "team-2", { intent: { kind: "evenGrid" }, asker: "card" });
    await flush();
    // A double click on team-1's name: its two clicks, then the rename.
    const entered = [deck.stage.enterFromCard("ws-1", "team-1"), deck.stage.enterFromCard("ws-1", "team-1")];
    deck.stage.renameStarted("ws-1");
    deck.door.release();
    expect((await shaped).kind).toBe("done");
    expect(await Promise.all(entered)).toEqual([DONE, DONE]);
    expect(viewOf(deck.store)?.teamOpen).toBeUndefined();
    expect(deck.unframed).toEqual([]);

    // With no rename since, a card's click opens its team.
    expect(await deck.stage.enterFromCard("ws-1", "team-1")).toEqual(DONE);
    expect(viewOf(deck.store)?.teamOpen).toBe("team-1");
  });

  it("takes the team's plaque down when its ⋯ takes the change back — another team's stays", async () => {
    const deck = await rig(deckWith());
    const plaque: Plaque = { kind: "shaped", workspaceId: "ws-1", team: "team-1", step: { kind: "evenGrid" } };
    deck.hints.show(plaque);
    deck.answer(2, { kind: "undone", unhide: [] });
    expect((await deck.stage.shape("ws-1", "team-1", { intent: { kind: "undo" }, asker: "crumb" })).kind).toBe("done");
    expect(deck.hints.current()).toBeNull();

    const other: Plaque = { kind: "shaped", workspaceId: "ws-1", team: "team-2", step: { kind: "evenGrid" } };
    deck.hints.show(other);
    deck.answer(3, { kind: "undone", unhide: [] });
    expect((await deck.stage.shape("ws-1", "team-1", { intent: { kind: "undo" }, asker: "crumb" })).kind).toBe("done");
    expect(deck.hints.current()).toBe(other);
  });

  it("takes the plaque's change back from its Undo: the plaque down at once, then Undo of its team asked as the plaque asks it, opening nothing", async () => {
    // The plaque of team-2, while team-1 is the open one.
    const deck = await rig(deckWith());
    const plaque: Plaque = { kind: "shaped", workspaceId: "ws-1", team: "team-2", step: { kind: "evenGrid" } };
    deck.hints.show(plaque);
    deck.answer(2, { kind: "undone", unhide: [] });

    const undone = deck.stage.undoPlaque(plaque);
    expect(deck.hints.current()).toBeNull();

    expect(await undone).toEqual({ kind: "done", outcome: { kind: "undone", unhide: [] } });
    expect(deck.asked).toEqual([["team-2", { kind: "undo" }]]);
    expect(viewOf(deck.store)?.teamOpen).toBe("team-1");
    expect(deck.hints.current()).toBeNull();
  });

  it("writes nothing the machine refused: its code answered and said in the hint channel, the view and its frames as they were", async () => {
    const deck = await rig(deckWith({ focus: ["pane-1"] }));
    const before = deck.store.getSnapshot();
    const write = vi.spyOn(deck.writes, "write");
    const asked = deck.door.calls.length;
    deck.answer(2, { kind: "refused", refusal: { kind: "nothingToUndo" } });

    expect(await deck.stage.shape("ws-1", "team-1", { intent: { kind: "undo" }, asker: "card" })).toEqual({ kind: "refused", refusal: { kind: "nothingToUndo" } });

    expect(write).not.toHaveBeenCalled();
    expect(deck.store.getSnapshot()).toBe(before);
    expect(deck.door.calls).toHaveLength(asked);
    expect(deck.hints.current()).toEqual({ kind: "shapeRefused", refusal: { kind: "nothingToUndo" } });
  });

  it("reveals the lead and ends spotlight when Focus answers late", async () => {
    const deck = await rig(deckWith({ minimized: ["pane-1"], focus: ["pane-2"] }));
    vi.useFakeTimers();
    const release = deck.holdAnswer();
    const focus = deck.stage.shape("ws-1", "team-1", { intent: { kind: "leadOthers" }, asker: "crumb" });
    await vi.advanceTimersByTimeAsync(5_100);
    release(1, { kind: "applied", step: { kind: "leadOthers", lead: "pane-1" } });
    expect((await focus).kind).toBe("done");
    expect(viewOf(deck.store)).toEqual({ teamOpen: "team-1" });
  });

  async function refusedAfterFocus(deck: Awaited<ReturnType<typeof rig>>, asker: ShapeAsk["asker"]) {
    vi.useFakeTimers();
    const release = deck.holdAnswer();
    const focus = deck.stage.shape("ws-1", "team-1", { intent: { kind: "leadOthers" }, asker });
    if (asker === "card") await deck.stage.enterTeam("ws-1", "team-1");
    deck.answer(2, { kind: "refused", refusal: { kind: "pairGone" } });
    const resized = deck.stage.shape("ws-1", "team-1", resize);
    await vi.advanceTimersByTimeAsync(5_001);
    expect((await resized).kind).toBe("refused");
    expect((await focus).kind).toBe("unanswered");
    return () => release(2, { kind: "applied", step: { kind: "leadOthers", lead: "pane-1" } });
  }

  it("shows a late Focus target after the following resize is refused", async () => {
    const deck = await rig(deckState({
      workspaces: [teamedWorkspace("ws-1", ["pane-1", "pane-2", "pane-3"])],
      activeId: "ws-1",
      viewByWs: { "ws-1": { teamOpen: "team-1", select: "pane-2", minimized: ["pane-1"] } },
    }));
    const release = await refusedAfterFocus(deck, "crumb");
    deck.store.dispatch({ type: "selectPane", wsId: "ws-1", paneId: "pane-3" });
    release();
    await vi.advanceTimersByTimeAsync(0);
    expect(viewOf(deck.store)).toEqual({ teamOpen: "team-1", select: "pane-3" });
    expect(deck.hints.current()).toEqual({ kind: "shapeRefused", refusal: { kind: "pairGone" } });
    expect(deck.asked.map(([, intent]) => intent.kind)).toEqual(["leadOthers", "resize"]);
  });

  it("keeps a newer maximized pane selected when an earlier Focus arrives", async () => {
    const deck = await rig(deckState({
      workspaces: [teamedWorkspace("ws-1", ["pane-1", "pane-2", "pane-3", "pane-4"])],
      activeId: "ws-1",
      viewByWs: { "ws-1": { minimized: ["pane-1", "pane-3"] } },
    }));
    const release = await refusedAfterFocus(deck, "card");
    await deck.stage.flipMaximized("ws-1", "pane-4");
    await deck.stage.show("ws-1", "pane-3");

    release();
    await vi.advanceTimersByTimeAsync(0);
    expect(viewOf(deck.store)).toMatchObject({ teamOpen: "team-1", select: "pane-3", focus: ["pane-3"] });
  });

  it.each(["stay", "visit team", "visit workspace"])("opens a late card Focus only on the original cards: %s", async (navigation) => {
    const deck = await rig(deckState({
      workspaces: [WORKSPACE, teamedWorkspace("ws-2", ["pane-9"], "team-9")],
      activeId: "ws-1",
    }));
    vi.useFakeTimers();
    const release = deck.holdAnswer();
    const focus = deck.stage.shape("ws-1", "team-1", { asker: "card", intent: { kind: "leadOthers" } });
    if (navigation === "visit team") {
      await deck.stage.enterTeam("ws-1", "team-1");
      await deck.stage.leaveTeam("ws-1");
    }
    if (navigation === "visit workspace") {
      deck.store.dispatch({ type: "selectWorkspace", id: "ws-2" });
      deck.store.dispatch({ type: "selectWorkspace", id: "ws-1" });
    }
    deck.answer(2, { kind: "refused", refusal: { kind: "nothingToUndo" } });
    const undo = deck.stage.shape("ws-1", "team-1", { asker: "card", intent: { kind: "undo" } });
    await vi.advanceTimersByTimeAsync(5_001);
    expect((await undo).kind).toBe("refused");
    expect((await focus).kind).toBe("unanswered");

    release(2, { kind: "applied", step: { kind: "leadOthers", lead: "pane-1" } });
    await vi.advanceTimersByTimeAsync(0);
    expect(viewOf(deck.store)?.teamOpen).toBe(navigation === "stay" ? "team-1" : undefined);
  });

  it.each([
    ["Even grid answers first", { intent: { kind: "evenGrid" }, asker: "crumb" }, { kind: "applied", step: { kind: "evenGrid" } }, true],
    ["Even grid's answer is late", { intent: { kind: "evenGrid" }, asker: "crumb" }, { kind: "applied", step: { kind: "evenGrid" } }, false],
    ["a resize is refused after the frame arrives", resize, { kind: "refused", refusal: { kind: "pairGone" } }, false],
  ] as const)("checks the successor before applying a planned Focus reveal: %s", async (_name, next, outcome, replyFirst) => {
    const deck = await rig(deckWith({ minimized: ["pane-1"] }));
    const release = await refusedAfterFocus(deck, "crumb");
    deck.door.hold();
    const frames = deck.door.calls.length;
    release();
    await vi.advanceTimersByTimeAsync(0);
    expect(deck.door.calls.length).toBeGreaterThan(frames);

    const reply = deck.holdAnswer();
    const successor = deck.stage.shape("ws-1", "team-1", next);
    await vi.advanceTimersByTimeAsync(0);
    expect(deck.asked[2]).toEqual(["team-1", next.intent]);
    if (outcome.kind === "applied") deck.door.rev = 3;
    if (replyFirst) {
      reply(deck.door.rev, outcome);
      await vi.advanceTimersByTimeAsync(0);
    }

    if (replyFirst) deck.door.release();
    else deck.door.give();
    const queued = vi.fn();
    void deck.writes.write(() => queued());
    await vi.advanceTimersByTimeAsync(0);
    expect(viewOf(deck.store)?.minimized).toEqual(["pane-1"]);
    expect(queued).toHaveBeenCalledOnce();
    deck.door.release();
    if (!replyFirst) reply(deck.door.rev, outcome);
    expect((await successor).kind).toBe(outcome.kind === "refused" ? "refused" : "done");
    await vi.advanceTimersByTimeAsync(0);
    expect(viewOf(deck.store)?.minimized).toEqual(outcome.kind === "refused" ? undefined : ["pane-1"]);
    expect(deck.asked.map(([, intent]) => intent.kind)).toEqual(["leadOthers", "resize", next.intent.kind]);
  });

  it("lets a successor use the team when an earlier shape never answers", async () => {
    const deck = await rig(deckWith({ minimized: ["pane-1"] }));
    vi.useFakeTimers();
    const release = deck.holdAnswer();
    const focus = deck.stage.shape("ws-1", "team-1", { intent: { kind: "leadOthers" }, asker: "crumb" });
    deck.answer(2, { kind: "applied", step: { kind: "evenGrid" } });
    const grid = deck.stage.shape("ws-1", "team-1", { intent: { kind: "evenGrid" }, asker: "crumb" });
    await vi.advanceTimersToNextTimerAsync();
    expect((await grid).kind).toBe("done");
    expect((await focus).kind).toBe("unanswered");
    release(1, { kind: "applied", step: { kind: "leadOthers", lead: "pane-1" } });
    await vi.advanceTimersByTimeAsync(0);
    expect(viewOf(deck.store)?.minimized).toEqual(["pane-1"]);
    expect(deck.hints.current()).toMatchObject({ kind: "shaped", step: { kind: "evenGrid" } });
  });

  it("writes nothing when its ask got no answer: the action failed, logged, and no answer said in the hint channel", async () => {
    const warn = vi.spyOn(log, "warn");
    const deck = await rig(deckWith({ focus: ["pane-1"] }));
    const before = deck.store.getSnapshot();
    const write = vi.spyOn(deck.writes, "write");

    expect(await deck.stage.shape("ws-1", "team-1", { intent: { kind: "evenGrid" }, asker: "crumb" })).toEqual({ kind: "unanswered" });

    expect(write).not.toHaveBeenCalled();
    expect(deck.store.getSnapshot()).toBe(before);
    expect(warn).toHaveBeenCalledExactlyOnceWith("web:stage", expect.stringMatching(/evenGrid of team-1: no app$/));
    expect(deck.hints.current()).toEqual({ kind: "shapeUnanswered" });
  });

  it("says the frames' no answer once — that the shape changed but is not shown, not again as an ask with no answer", async () => {
    const deck = await rig(deckWith({ focus: ["pane-1"] }));
    const show = vi.spyOn(deck.hints, "show");
    const shaped = vi.spyOn(deck.hints, "shaped");
    deck.door.fail({ kind: "unreachable" });
    deck.answer(2, { kind: "applied", step: { kind: "evenGrid" } });

    expect(await deck.stage.shape("ws-1", "team-1", { intent: { kind: "evenGrid" }, asker: "crumb" })).toEqual({
      kind: "failed",
      fault: { kind: "unreachable" },
      outcome: { kind: "applied", step: { kind: "evenGrid" } },
    });

    expect(shaped.mock.calls).toEqual([[{ kind: "show", hint: { kind: "shapeUnshown" } }]]);
    expect(show).not.toHaveBeenCalled();
  });

  it("says nothing changed on the frames' fault after a shape unchanged, as for any action", async () => {
    const deck = await rig(deckWith({ focus: ["pane-1"] }));
    const show = vi.spyOn(deck.hints, "show");
    const shaped = vi.spyOn(deck.hints, "shaped");
    deck.door.fail({ kind: "unreachable" });
    deck.answer(2, { kind: "unchanged" });

    expect(await deck.stage.shape("ws-1", "team-1", { intent: { kind: "leadOthers" }, asker: "crumb" })).toEqual({
      kind: "failed",
      fault: { kind: "unreachable" },
      outcome: { kind: "unchanged" },
    });

    expect(shaped.mock.calls).toEqual([[{ kind: "show", hint: { kind: "stageFailed", fault: { kind: "unreachable" } } }]]);
    expect(show).not.toHaveBeenCalled();
  });

  it("writes nothing on the frames' fault: the view as it was, the action failed, its code logged, and the shape said changed but not shown", async () => {
    const warn = vi.spyOn(log, "warn");
    const deck = await rig(deckWith({ focus: ["pane-1"] }));
    const before = deck.store.getSnapshot();
    deck.door.fail({ kind: "refused", why: { kind: "noChrome" } });
    deck.answer(2, { kind: "applied", step: { kind: "evenGrid" } });

    expect(await deck.stage.shape("ws-1", "team-1", { intent: { kind: "evenGrid" }, asker: "crumb" })).toEqual({
      kind: "failed",
      fault: { kind: "refused", why: { kind: "noChrome" } },
      outcome: { kind: "applied", step: { kind: "evenGrid" } },
    });

    expect(deck.store.getSnapshot()).toBe(before);
    expect(warn).toHaveBeenCalledWith("web:stage", expect.stringContaining('"noChrome"'));
    expect(deck.hints.current()).toEqual({ kind: "shapeUnshown" });
  });
});

describe("a divider's release past the minimum, from the stage's writer", () => {
  /** What the page asks when a divider is released past the minimum of
   * the side of pane-2. */
  const released: ShapeAsk = { intent: { kind: "gestureMinimized", panes: ["pane-2"] }, asker: "divider" };

  it("minimizes the side the machine answered as one write with the frame of its state in, the plaque up — and its Undo brings it back", async () => {
    const deck = await rig(deckWith({ select: "pane-2" }));
    const revision = deck.store.revision();
    const asked = deck.door.calls.length;
    deck.answer(2, { kind: "visibility", attempt: 11, change: "hide", panes: ["pane-2"] });
    deck.answer(2, { kind: "applied", step: { kind: "minimized", panes: ["pane-2"] } });

    expect(await deck.stage.shape("ws-1", "team-1", released)).toEqual({
      kind: "done",
      outcome: { kind: "applied", step: { kind: "minimized", panes: ["pane-2"] } },
    });

    expect(viewOf(deck.store)).toEqual({ teamOpen: "team-1", select: "pane-1", minimized: ["pane-2"] });
    expect(deck.store.revision()).toBe(revision + 1);
    expect(deck.unframed).toEqual([]);
    expect(deck.door.calls.slice(asked)).toEqual([[expect.objectContaining({ team: "team-1", view: { hidden: ["pane-2"], maximized: null } })]]);
    expect(await deck.frames.prepare(deck.store.getSnapshot(), { team: "team-1", rev: 2 })).toEqual({ kind: "ready" });
    const plaque = deck.hints.current();
    expect(plaque).toEqual({ kind: "shaped", workspaceId: "ws-1", team: "team-1", step: { kind: "minimized", panes: ["pane-2"] } });
    if (plaque?.kind !== "shaped") throw new Error("no plaque");
    expect(hintView(plaque)).toEqual({
      text: "Minimized",
      undo: { label: "Undo", plaque },
    });

    const undoCommand: Outcome = { kind: "visibility", attempt: 12, change: "show", panes: ["pane-2"] };
    deck.answer(3, undoCommand);
    deck.door.fail({ kind: "unreachable" });
    expect((await deck.stage.undoPlaque(plaque)).kind).toBe("failed");
    expect(viewOf(deck.store)?.minimized).toEqual(["pane-2"]);
    expect(deck.hints.current()).toEqual({ kind: "stageFailed", fault: { kind: "unreachable" } });

    deck.answer(4, { ...undoCommand, attempt: 13 });
    deck.answer(4, { kind: "undone", unhide: ["pane-2"] });
    expect(await deck.stage.shape("ws-1", "team-1", { intent: { kind: "undo" }, asker: "crumb" })).toEqual({ kind: "done", outcome: { kind: "undone", unhide: ["pane-2"] } });
    expect(deck.asked).toEqual([
      ["team-1", { kind: "gestureMinimized", panes: ["pane-2"] }],
      ["team-1", { kind: "visibilityWritten", attempt: 11, panes: ["pane-2"] }],
      ["team-1", { kind: "undo" }],
      ["team-1", { kind: "undo" }],
      ["team-1", { kind: "visibilityWritten", attempt: 13, panes: ["pane-2"] }],
    ]);
    expect(viewOf(deck.store)).toEqual({ teamOpen: "team-1", select: "pane-1" });
    expect(deck.unframed).toEqual([]);
  });

  it.each(["still minimized", "newer hint", "shown from the tray"])("recovers a lost visibility confirmation (%s)", async (scenario) => {
    const deck = await rig(deckWith());
    vi.useFakeTimers();
    deck.answer(2, { kind: "visibility", attempt: 5, change: "hide", panes: ["pane-2"] });
    deck.holdAnswer();
    const hidden = deck.stage.shape("ws-1", "team-1", released);
    await vi.advanceTimersByTimeAsync(0);
    await vi.advanceTimersToNextTimerAsync();
    expect((await hidden).kind).toBe("confirming");
    expect(viewOf(deck.store)?.minimized).toEqual(["pane-2"]);
    const acknowledge = deck.holdAnswer();
    await vi.advanceTimersToNextTimerAsync();
    if (scenario === "shown from the tray") {
      await deck.stage.show("ws-1", "pane-2");
      expect(viewOf(deck.store)?.minimized).toBeUndefined();
    }
    const landed = deck.store.revision();
    const other: Plaque = { kind: "shaped", workspaceId: "ws-1", team: "team-2", step: { kind: "evenGrid" } };
    if (scenario === "newer hint") deck.hints.show(other);
    const step: UndoKind = { kind: "minimized", panes: ["pane-2"] };
    acknowledge(3, { kind: "applied", step });
    await vi.advanceTimersByTimeAsync(0);
    expect(deck.asked.slice(1)).toEqual([
      ["team-1", { kind: "visibilityWritten", attempt: 5, panes: ["pane-2"] }],
      ["team-1", { kind: "visibilityWritten", attempt: 5, panes: ["pane-2"] }],
    ]);
    if (scenario === "shown from the tray") expect(deck.hints.current()).toBeNull();
    else if (scenario === "newer hint") expect(deck.hints.current()).toEqual(other);
    else expect(deck.hints.current()).toEqual({ kind: "shaped", workspaceId: "ws-1", team: "team-1", step });
    expect(deck.store.revision()).toBe(landed);
  });

  it("keeps Undo from consuming an older step while the gesture is unconfirmed", async () => {
    const deck = await rig(deckWith());
    vi.useFakeTimers();
    deck.answer(2, { kind: "visibility", attempt: 7, change: "hide", panes: ["pane-2"] });
    await deck.stage.shape("ws-1", "team-1", released);
    const undo: ShapeAsk = { intent: { kind: "undo" }, asker: "crumb" };
    await deck.stage.shape("ws-1", "team-1", undo);
    expect(deck.asked.map(([, intent]) => intent.kind)).toEqual(["gestureMinimized", "visibilityWritten", "visibilityWritten"]);
    deck.answer(3, { kind: "applied", step: { kind: "minimized", panes: ["pane-2"] } });
    deck.answer(4, { kind: "visibility", attempt: 8, change: "show", panes: ["pane-2"] });
    deck.answer(4, { kind: "undone", unhide: ["pane-2"] });
    expect((await deck.stage.shape("ws-1", "team-1", undo)).kind).toBe("done");
    expect(viewOf(deck.store)?.minimized).toBeUndefined();
  });

  it("releases a lost frame and ignores its late answer after another shape", async () => {
    const deck = await rig(deckWith());
    vi.useFakeTimers();
    deck.door.hold();
    deck.answer(2, { kind: "visibility", attempt: 5, change: "hide", panes: ["pane-2"] });
    const hidden = deck.stage.shape("ws-1", "team-1", released);
    await vi.advanceTimersByTimeAsync(0);
    deck.answer(3, { kind: "applied", step: { kind: "evenGrid" } });
    const grid = deck.stage.shape("ws-1", "team-1", { intent: { kind: "evenGrid" }, asker: "crumb" });
    await vi.advanceTimersToNextTimerAsync();
    expect(deck.asked.map(([, intent]) => intent.kind)).toEqual(["gestureMinimized", "evenGrid"]);
    deck.door.release();
    expect((await hidden).kind).toBe("failed");
    expect((await grid).kind).toBe("done");
    expect(viewOf(deck.store)?.minimized).toBeUndefined();
  });

  it("applies visibility from a host that answers the gesture and Undo directly", async () => {
    const deck = await rig(deckWith());
    deck.answer(2, { kind: "applied", step: { kind: "minimized", panes: ["pane-2"] } });
    await deck.stage.shape("ws-1", "team-1", released);
    expect(viewOf(deck.store)?.minimized).toEqual(["pane-2"]);
    deck.answer(3, { kind: "undone", unhide: ["pane-2"] });
    await deck.stage.shape("ws-1", "team-1", { intent: { kind: "undo" }, asker: "crumb" });
    expect(viewOf(deck.store)?.minimized).toBeUndefined();
    expect(deck.asked).toHaveLength(2);
  });

  it("takes the plaque of its team down once a divider's resize took the team's one Undo — so no Undo is asked under its name — and leaves another team's", async () => {
    const deck = await rig(deckWith({ select: "pane-2" }));
    deck.answer(2, { kind: "visibility", attempt: 5, change: "hide", panes: ["pane-2"] });
    deck.answer(2, { kind: "applied", step: { kind: "minimized", panes: ["pane-2"] } });
    await deck.stage.shape("ws-1", "team-1", released);
    expect(deck.hints.current()).toEqual({ kind: "shaped", workspaceId: "ws-1", team: "team-1", step: { kind: "minimized", panes: ["pane-2"] } });

    // Another boundary of the team dragged while the plaque is up: the
    // machine's one step of the team is the resize now.
    deck.answer(3, { kind: "applied", step: { kind: "resized" } });
    await deck.stage.shape("ws-1", "team-1", resize);
    expect(deck.hints.current()).toBeNull();

    // The plaque of team-2 stays through a resize of team-1.
    const other: Plaque = { kind: "shaped", workspaceId: "ws-1", team: "team-2", step: { kind: "evenGrid" } };
    deck.hints.show(other);
    deck.answer(4, { kind: "applied", step: { kind: "resized" } });
    await deck.stage.shape("ws-1", "team-1", resize);
    expect(deck.hints.current()).toBe(other);
  });

  it("keeps the last member on its grid as a minimize from the header does: refused by its one rule, nothing more", async () => {
    // pane-1 minimized since the press: pane-2 is the last on team-1's grid.
    const deck = await rig(deckWith({ select: "pane-2", minimized: ["pane-1"] }));
    const before = deck.store.getSnapshot();
    deck.answer(2, { kind: "visibility", attempt: 5, change: "hide", panes: ["pane-2"] });
    deck.answer(2, { kind: "unchanged" });

    expect((await deck.stage.shape("ws-1", "team-1", released)).kind).toBe("done");

    expect(deck.store.getSnapshot()).toBe(before);
    expect(deck.asked[deck.asked.length - 1]).toEqual(["team-1", { kind: "visibilityWritten", attempt: 5, panes: [] }]);
    expect(deck.hints.current()).toBeNull();
  });

  it.each<[string, Outcome | null]>([
    ["unchanged", { kind: "unchanged" }],
    ["refused", { kind: "refused", refusal: { kind: "notRead" } }],
    ["not answered", null],
    ["applied as another step", { kind: "applied", step: { kind: "resized" } }],
  ])("minimizes no one when the machine's answer is %s", async (_, outcome) => {
    const deck = await rig(deckWith({ select: "pane-2" }));
    const before = deck.store.getSnapshot();
    if (outcome !== null) deck.answer(2, outcome);

    await deck.stage.shape("ws-1", "team-1", released);

    expect(deck.store.getSnapshot()).toBe(before);
  });
});
