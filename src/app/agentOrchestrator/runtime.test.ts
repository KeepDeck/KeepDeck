import { afterEach, describe, expect, it, vi } from "vitest";
import type { DeckState, Pane, Workspace } from "../../domain/deck";
import { deckState, teamedWorkspace } from "../../domain/deck/reducer.testSupport";
import type { TileAnswer } from "../../ipc/arrangement";
import type { Cmd } from "../../ipc/generated/lifecycle/Cmd";
import type { CommandId } from "../../ipc/generated/lifecycle/CommandId";
import type { ExitReport } from "../../ipc/generated/lifecycle/ExitReport";
import type { LeaseAsk } from "../../ipc/generated/lifecycle/LeaseAsk";
import type { PermitId } from "../../ipc/generated/lifecycle/PermitId";
import type { Reply } from "../../ipc/generated/lifecycle/Reply";
import type { Snapshot } from "../../ipc/generated/lifecycle/Snapshot";
import type { Seating } from "../../ipc/generated/roles/Seating";
import { createDeckStore, type DeckStore } from "../deckStore";
import { deckQueue } from "../deckWrites.test-support";
import { createDeckCommands } from "../lifecycle/deckCommands";
import { judged, rosterDoors } from "../lifecycle/rosterDoors.test-support";
import type { PaneLaunch, PaneSessionState, PaneSpawnSpec } from "../ptyManager";
import { EMPTY_SPAWN_CONTEXT } from "../spawnSpecs";
// Straight from the module: the barrel deliberately does not carry it.
import { resetPaneSpawnSpecs } from "../spawnSpecs/cache";
import { agentContribution, spawnPluginsWith } from "../spawnSpecs/planTestSupport";
import type { FirstSizePort, LifecycleMachinePort, SessionRegistryPort } from ".";
import { createAgentOrchestratorRuntime } from "./runtime";

const disposals: (() => void)[] = [];
afterEach(() => {
  for (const dispose of disposals.splice(0)) dispose();
  // The plan cache is the module's, and so are its listeners: each
  // orchestrator below subscribes to it and is never torn down.
  resetPaneSpawnSpecs();
  vi.restoreAllMocks();
});

/** Past every microtask the chains already set going: to the next turn of
 * the timers. */
const flush = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

/** The machine's word once its barrier is down: open, naming no pane. */
const OPEN: Snapshot = {
  open: true,
  sessionsDown: false,
  forgotten: { workspaces: [], teams: [], panes: [] },
  workspaces: {},
  teams: {},
  gates: {},
  panes: {},
  commands: [],
  operations: { begunBelow: 0, open: [] },
  starts: null,
};

const ready = (cols: number, rows: number): TileAnswer => ({ kind: "answered", size: { kind: "ready", grid: { cols, rows } } });
const NOT_YET: TileAnswer = { kind: "answered", size: { kind: "notYet", missing: { kind: "area" } } };

/**
 * The tile door as the orchestrator asks it: each ask waits for the
 * test's answer, given to the oldest ask still waiting; `moved` says a
 * fact a first size waits on moved, as the arrangement says it.
 */
function sizeDoor() {
  const waiting: { answer: (answer: TileAnswer) => void; fail: (error: Error) => void }[] = [];
  let moved = () => {};
  const port = {
    ask: vi.fn(
      (_ws: Workspace, _pane: Pane) =>
        new Promise<TileAnswer>((answer, fail) => {
          waiting.push({ answer, fail });
        }),
    ),
    key: () => "",
    claimed: () => Promise.resolve(),
    subscribe(listener: () => void) {
      moved = listener;
      return () => {};
    },
  } satisfies FirstSizePort;
  const oldest = () => {
    const ask = waiting.shift();
    if (ask === undefined) throw new Error("no size ask is waiting");
    return ask;
  };
  return {
    port,
    /** The asks no answer has reached yet. */
    waiting: () => waiting.length,
    answer: (answer: TileAnswer) => oldest().answer(answer),
    fail: (error: Error) => oldest().fail(error),
    moved: () => moved(),
  };
}

/**
 * The orchestrator over the real deck holding `state`, building each
 * pane's plan for a claude-shaped agent, with the ports its launch goes
 * through observed: the tile door (`size`), the machine — open, granting
 * each lease the next permit — and the session registry, where a pane
 * acquired is starting from then on.
 */
function orchestratorOver(state: DeckState, store: DeckStore = createDeckStore(state)) {
  const size = sizeDoor();
  let permits = 0;
  const machine = {
    send: vi.fn(async (): Promise<Reply> => ({ kind: "unavailable" })),
    lease: vi.fn(async (_ask: LeaseAsk): Promise<Reply> => ({ kind: "answered", answer: { kind: "leased", permit: (permits += 1) } })),
    release: vi.fn(async (_permit: PermitId) => {}),
    snapshot: () => OPEN,
    subscribe: () => () => {},
    hookEnded: () => {},
    due: () => true,
    exitObserved: vi.fn(async (_report: ExitReport): Promise<Reply> => ({ kind: "unavailable" })),
  } satisfies LifecycleMachinePort;
  const processes = new Map<string, PaneSessionState>();
  const opens = new Map<string, CommandId | null>();
  const sessions = {
    subscribe: () => () => {},
    state: (paneId: string): PaneSessionState => processes.get(paneId) ?? { kind: "none" },
    isLaunched: () => false,
    acquire: vi.fn((paneId: string, _spec: PaneSpawnSpec, launch: PaneLaunch) => {
      processes.set(paneId, { kind: "starting" });
      opens.set(paneId, launch.open ?? null);
    }),
    opened: (paneId: string) => opens.get(paneId) ?? null,
    close: async () => {},
  } satisfies SessionRegistryPort;
  const orchestrator = createAgentOrchestratorRuntime({
    deck: store,
    stage: { wakePanes: async () => ({ kind: "done" }) },
    spawnContext: { get: () => EMPTY_SPAWN_CONTEXT, subscribe: () => () => {} },
    agents: { commands: () => new Map([["claude", "claude"]]), ready: async () => {}, subscribe: () => () => {} },
    launchPolicy: { parkOnLaunch: () => false, subscribe: () => () => {} },
    sessions,
    plugins: spawnPluginsWith([agentContribution({ id: "claude" })]).plugins,
    probe: async () => ({ exists: true }),
    skills: { skillsFor: async () => null },
    mcpAccess: async () => ({ entries: [] }),
    armCwd: async () => {},
    planInputs: { of: () => null, subscribe: () => () => {} },
    lifecycle: { retire: () => {} },
    machine,
    firstSize: size.port,
    transcripts: { locateTranscript: async () => null },
    bindings: { subscribe: () => () => {} },
  });
  /** Each pane asked a size of, in order. */
  const asked = () => size.port.ask.mock.calls.map(([, pane]) => pane.id);
  return { store, size, machine, sessions, opens, orchestrator, asked };
}

/** The pane's launch as the machine is asked to lease it. */
const leaseOf = (workspace: string, pane: string): LeaseAsk => ({ kind: "launch", workspace, owner: { kind: "pane", pane }, dir: "/tmp" });

/** The pane acquired in `cols` × `rows`, under `permit`. */
const startOf = (pane: string, cols: number, rows: number, permit: PermitId) => [
  pane,
  expect.objectContaining({ command: "claude", cwd: "/tmp", cols, rows, mode: "pane" }),
  { permit, owner: { kind: "pane", pane } },
];

/** pane-1, on the workspace on screen, with nothing holding it down. */
const ONE = deckState({ workspaces: [teamedWorkspace("ws-1", ["pane-1"])], activeId: "ws-1" });

describe("a launch's first size, asked of the arrangement", () => {
  it("asks for no permit while the size is not yet known, and asks again only once a fact it waits on moves — then starts in the size asked after the permit", async () => {
    const { store, size, machine, sessions, asked } = orchestratorOver(ONE);
    await flush();
    expect(asked()).toEqual(["pane-1"]);
    size.answer(NOT_YET);
    await flush();
    expect(machine.lease).not.toHaveBeenCalled();

    // The deck moving is no fact a first size waits on: no second ask.
    store.dispatch({ type: "renameTeam", wsId: "ws-1", teamId: "team-1", name: "renamed" });
    await flush();
    expect(asked()).toEqual(["pane-1"]);

    // A fact moved: asked again, leased, asked once more of the deck as it
    // stands with the permit in hand — and started in that last size.
    size.moved();
    await flush();
    expect(asked()).toEqual(["pane-1", "pane-1"]);
    size.answer(ready(80, 24));
    await flush();
    expect(machine.lease.mock.calls).toEqual([[leaseOf("ws-1", "pane-1")]]);
    expect(asked()).toHaveLength(3);
    size.answer(ready(100, 30));
    await flush();
    expect(sessions.acquire.mock.calls).toEqual([startOf("pane-1", 100, 30, 1)]);
    expect(machine.release).not.toHaveBeenCalled();
  });

  it.each<[string, (size: ReturnType<typeof sizeDoor>) => void]>([
    ["refused", (size) => size.answer({ kind: "fault", fault: { kind: "refused", why: { kind: "notAMember" } } })],
    ["not answered", (size) => size.answer({ kind: "fault", fault: { kind: "unreachable" } })],
    ["failed", (size) => size.fail(new Error("the door broke"))],
  ])("waits the same way after a size ask %s: no permit, and no ask again until a fact moves", async (_how, give) => {
    const { store, size, machine, sessions, asked } = orchestratorOver(ONE);
    await flush();
    give(size);
    await flush();
    store.dispatch({ type: "renameTeam", wsId: "ws-1", teamId: "team-1", name: "renamed" });
    await flush();
    expect(asked()).toEqual(["pane-1"]);
    expect(machine.lease).not.toHaveBeenCalled();

    size.moved();
    await flush();
    size.answer(ready(80, 24));
    await flush();
    size.answer(ready(80, 24));
    await flush();
    expect(sessions.acquire.mock.calls).toEqual([startOf("pane-1", 80, 24, 1)]);
  });

  it("loses no fact that moves while the size is asked: once the answer says not yet, it asks again by itself", async () => {
    const { size, machine, sessions, asked } = orchestratorOver(ONE);
    await flush();
    // Moved while the ask is out: no second ask beside it.
    size.moved();
    await flush();
    expect(asked()).toEqual(["pane-1"]);

    size.answer(NOT_YET);
    await flush();
    expect(asked()).toEqual(["pane-1", "pane-1"]);
    expect(machine.lease).not.toHaveBeenCalled();

    size.answer(ready(80, 24));
    await flush();
    size.answer(ready(80, 24));
    await flush();
    expect(sessions.acquire.mock.calls).toEqual([startOf("pane-1", 80, 24, 1)]);
  });

  it("gives the permit back and starts nothing when the size is gone once the permit is in — and leases anew once a fact moves", async () => {
    const { size, machine, sessions } = orchestratorOver(ONE);
    await flush();
    size.answer(ready(80, 24));
    await flush();
    expect(machine.lease).toHaveBeenCalledTimes(1);
    size.answer(NOT_YET);
    await flush();
    expect(machine.release.mock.calls).toEqual([[1]]);
    expect(sessions.acquire).not.toHaveBeenCalled();
    expect(size.waiting()).toBe(0);

    size.moved();
    await flush();
    size.answer(ready(80, 24));
    await flush();
    size.answer(ready(90, 24));
    await flush();
    expect(machine.lease).toHaveBeenCalledTimes(2);
    expect(sessions.acquire.mock.calls).toEqual([startOf("pane-1", 90, 24, 2)]);
    expect(machine.release.mock.calls).toEqual([[1]]);
  });
});

/**
 * ws-1 on screen, empty; ws-2 off it, its team open there and holding
 * pane-old, which never started — and the deck's owner of lifecycle
 * commands over the same deck, writing through the deck's one queue,
 * telling the orchestrator each member a write seated, as the app wires
 * them.
 */
function offScreen() {
  const away = teamedWorkspace("ws-2", ["pane-old"], "team-n");
  const store = createDeckStore(
    deckState({ workspaces: [teamedWorkspace("ws-1", []), away], activeId: "ws-1", viewByWs: { "ws-2": { teamOpen: "team-n" } } }),
  );
  const run = orchestratorOver(store.getSnapshot(), store);
  const queue = deckQueue(store);
  disposals.push(queue.dispose);
  const doors = rosterDoors();
  const owner = createDeckCommands(store, queue.writes, doors, {
    suspendedToTray: () => false,
    seated: (paneIds) => run.orchestrator.seated(paneIds),
    facts: run.orchestrator.startFacts,
    due: () => true,
  });
  const seat = (pane: string): Promise<unknown> =>
    owner.carry({ id: { op: 1, index: 0 }, owner: "deck", cmd: { kind: "addPane", workspace: "ws-2", team: "team-n", pane, draft: { agentType: "claude", role: "impl-1" } } satisfies Cmd });
  return { ...run, queue, doors, seat };
}

describe("a member seated in a workspace not on screen", () => {
  it("starts once, after the write that seats it is in — planned again while its frame was asked — and its workspace stays off screen", async () => {
    const { store, size, machine, sessions, queue, seat, asked } = offScreen();
    await flush();
    // Off screen and owed nothing: the old member never starts.
    expect(asked()).toEqual([]);

    queue.door.hold();
    const seating = seat("pane-bg");
    await flush();
    // The deck moves while the seat's frame is asked — the old member
    // minimized: the queue plans the seat again, on the deck as it then
    // stands, and asks the frame that deck makes. Nothing starts before the
    // write is in.
    store.dispatch({ type: "toggleMinimize", wsId: "ws-2", paneId: "pane-old" });
    await flush();
    expect(asked()).toEqual([]);
    queue.door.release();
    expect(await seating).toMatchObject({ kind: "seated", panes: ["pane-bg"] });
    // Written with the frame of the deck it made already in: the seat's
    // revision is not one the deck reached unframed, as a write of the old
    // plan, landing before that frame was asked, would be.
    expect(queue.unframed).not.toContain(store.revision());
    expect(queue.door.calls[queue.door.calls.length - 1]).toEqual([{ team: "team-n", members: ["pane-old", "pane-bg"], view: { hidden: ["pane-old"], maximized: null } }]);
    expect(store.getSnapshot().viewByWs["ws-2"]?.minimized).toEqual(["pane-old"]);
    await flush();

    expect(asked()).toEqual(["pane-bg"]);
    size.answer(ready(80, 24));
    await flush();
    size.answer(ready(80, 24));
    await flush();
    expect(machine.lease.mock.calls).toEqual([[leaseOf("ws-2", "pane-bg")]]);
    expect(sessions.acquire.mock.calls).toEqual([startOf("pane-bg", 80, 24, 1)]);
    expect(store.getSnapshot().activeId).toBe("ws-1");

    // Started, it is owed no more: nothing moving starts it again.
    size.moved();
    await flush();
    expect(asked()).toEqual(["pane-bg", "pane-bg"]);
    expect(sessions.acquire).toHaveBeenCalledTimes(1);
  });

  it("starts nothing for a seat the catalog refuses or the frames fail", async () => {
    const { store, machine, sessions, queue, doors, seat, asked } = offScreen();
    await flush();
    doors.admit.mockResolvedValueOnce(judged<Seating>({ kind: "refused", refusal: { why: { kind: "taken" }, address: "impl-1", open: [] } }));
    expect(await seat("pane-bg")).toMatchObject({ kind: "rejected" });
    queue.door.fail({ kind: "refused", why: { kind: "noChrome" } });
    expect(await seat("pane-bg")).toEqual({ kind: "rejected", why: { kind: "failed" } });
    await flush();

    expect(store.getSnapshot().workspaces.flatMap((ws) => ws.panes.map((pane) => pane.id))).toEqual(["pane-old"]);
    expect(asked()).toEqual([]);
    expect(machine.lease).not.toHaveBeenCalled();
    expect(sessions.acquire).not.toHaveBeenCalled();
  });
});

describe("a process's end", () => {
  const PLAN: CommandId = { op: 4, index: 1 };
  const OPENED: CommandId = { op: 4, index: 3 };

  /** pane-1, parked — nothing of the page's own starts it — opened by the
   * machine's own steps under permit 11, its plan fresh. */
  async function openedByTheMachine() {
    const ws = teamedWorkspace("ws-1", ["pane-1"]);
    const run = orchestratorOver(deckState({ workspaces: [{ ...ws, panes: ws.panes.map((pane) => ({ ...pane, idle: { reason: "parked" as const } })) }], activeId: "ws-1" }));
    const facts = run.orchestrator.startFacts.current();
    const pane = facts.panes["pane-1"];
    run.machine.snapshot = () => ({
      ...OPEN,
      starts: { seq: facts.seq, panes: { "pane-1": { run: 4, reach: { kind: "starting" }, cause: "ready", canWake: false, missingDir: null, occupied: null, permit: 11 } } },
    });
    const target = { workspace: "ws-1", instance: pane.instance, pane: "pane-1", run: 4, input: pane.input };
    const carry = (id: CommandId, cmd: Cmd) => run.orchestrator.runState.runState.carry({ id, owner: "runState", cmd });
    expect(await carry(PLAN, { kind: "preparePlan", target, mode: { kind: "fresh" }, cwd: "/tmp" })).toEqual({
      kind: "start",
      result: { kind: "prepared", result: { kind: "ready", plan: PLAN } },
    });
    const open: Cmd = { kind: "openPane", target, plan: PLAN, mode: { kind: "fresh" }, permit: 11, owner: { kind: "pane", pane: "pane-1" }, dir: "/tmp", cols: 100, rows: 30, epoch: pane.sizeEpoch };
    expect(await carry(OPENED, open)).toEqual({ kind: "start", result: { kind: "handedOff", open: OPENED } });
    expect(run.sessions.acquire).toHaveBeenCalledWith("pane-1", expect.objectContaining({ command: "claude", cwd: "/tmp", cols: 100, rows: 30 }), {
      permit: 11,
      owner: { kind: "pane", pane: "pane-1" },
      open: OPENED,
    });
    return run;
  }

  it("is the machine's to take up for a launch it opened, decided in the order the ends came", async () => {
    const { orchestrator, machine } = await openedByTheMachine();
    let answer: (reply: Reply) => void = () => {};
    machine.exitObserved.mockReturnValueOnce(new Promise<Reply>((give) => (answer = give)));
    const said: string[] = [];
    void orchestrator.exitObserved("ws-1", "pane-1", 1).then((taken) => said.push(`pane-1 ${String(taken)}`));
    // An end of no launch of the machine's: a rejected resume's, or none.
    void orchestrator.exitObserved("ws-1", "pane-9", 1).then((taken) => said.push(`pane-9 ${String(taken)}`));
    await flush();
    expect(said).toEqual([]);
    answer({ kind: "answered", answer: { kind: "exitObserved", action: "handled" } });
    await flush();
    expect(said).toEqual(["pane-1 true", "pane-9 false"]);
    expect(machine.exitObserved).toHaveBeenCalledTimes(1);
    expect(machine.exitObserved).toHaveBeenCalledWith(expect.objectContaining({ workspace: "ws-1", pane: "pane-1", run: 4, open: OPENED, code: 1 }));

    // The same end told again, its slot still holding the launch: told
    // the machine again under the same launch, it is decided as it was —
    // never handed to the page's own recovery.
    machine.exitObserved.mockResolvedValueOnce({ kind: "answered", answer: { kind: "exitObserved", action: "handled" } });
    expect(await orchestrator.exitObserved("ws-1", "pane-1", 1)).toBe(true);
    expect(machine.exitObserved).toHaveBeenCalledTimes(2);
    expect(machine.exitObserved).toHaveBeenLastCalledWith(expect.objectContaining({ workspace: "ws-1", pane: "pane-1", run: 4, open: OPENED }));
  });

  it("takes nothing up the machine left to the page, did not answer, or could not be asked — and never rejects", async () => {
    const answers: (() => Promise<Reply>)[] = [
      () => Promise.resolve({ kind: "answered", answer: { kind: "exitObserved", action: "leave" } }),
      () => Promise.resolve({ kind: "unavailable" }),
      () => Promise.reject(new Error("the door failed")),
    ];
    for (const reply of answers) {
      const { orchestrator, machine } = await openedByTheMachine();
      machine.exitObserved.mockImplementationOnce(reply);
      expect(await orchestrator.exitObserved("ws-1", "pane-1", 1)).toBe(false);
      expect(machine.exitObserved).toHaveBeenCalledTimes(1);
    }
  });

  it("reads which launch ended as it ends, not once the ends before it are decided", async () => {
    const { orchestrator, machine, opens } = await openedByTheMachine();
    machine.exitObserved.mockResolvedValueOnce({ kind: "answered", answer: { kind: "exitObserved", action: "handled" } });
    const taken = orchestrator.exitObserved("ws-1", "pane-1", 1);
    // Its slot holds another launch before the end's turn comes.
    opens.set("pane-1", { op: 12, index: 0 });
    expect(await taken).toBe(true);
    expect(machine.exitObserved).toHaveBeenCalledWith(expect.objectContaining({ open: OPENED, code: 1 }));
  });
});
