import type { AgentContribution } from "@keepdeck/plugin-api";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { DeckState, Pane, Workspace } from "../../domain/deck";
import { deckState, teamedWorkspace } from "../../domain/deck/reducer.testSupport";
import type { TileAnswer } from "../../ipc/arrangement";
import type { Cmd } from "../../ipc/generated/lifecycle/Cmd";
import type { CommandId } from "../../ipc/generated/lifecycle/CommandId";
import type { ExitReport } from "../../ipc/generated/lifecycle/ExitReport";
import type { Intent } from "../../ipc/generated/lifecycle/Intent";
import type { ModelChoice } from "../../ipc/generated/lifecycle/ModelChoice";
import type { Reply } from "../../ipc/generated/lifecycle/Reply";
import type { Snapshot } from "../../ipc/generated/lifecycle/Snapshot";
import type { WakeFailure } from "../../ipc/generated/lifecycle/WakeFailure";
import { wakeFailedText } from "../../presentation/lifecycleWords";
import { createDeckStore, type DeckStore } from "../deckStore";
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
  page: 1,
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
 * pane's plan for a claude-shaped agent, with the ports a start goes
 * through observed: the tile door (`size`), the machine — open — and the
 * session registry, where a pane acquired is starting from then on.
 */
function orchestratorOver(state: DeckState, store: DeckStore = createDeckStore(state), agent = agentContribution({ id: "claude" })) {
  const size = sizeDoor();
  const told = new Set<() => void>();
  const machine = {
    send: vi.fn(async (_intent: Intent): Promise<Reply> => ({ kind: "unavailable" })),
    snapshot: () => OPEN,
    subscribe(listener: () => void) {
      told.add(listener);
      return () => told.delete(listener);
    },
    hookEnded: () => {},
    due: (_id: CommandId): boolean => true,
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
    releaseTerminal: vi.fn(),
    seatOf: () => undefined,
    deck: store,
    spawnContext: { get: () => EMPTY_SPAWN_CONTEXT, subscribe: () => () => {} },
    agents: { entries: () => new Map([["claude", { command: "claude", supportsResume: true }]]), ready: async () => {}, subscribe: () => () => {} },
    sessions,
    plugins: spawnPluginsWith([agent]).plugins,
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
  /** The machine's snapshot moved: whoever reads it is told. */
  const machineMoved = () => {
    for (const listener of [...told]) listener();
  };
  return { store, size, machine, sessions, opens, orchestrator, asked, machineMoved };
}

/** pane-1, on the workspace on screen, with nothing holding it down. */
const ONE = deckState({ workspaces: [teamedWorkspace("ws-1", ["pane-1"])], activeId: "ws-1" });

describe("a pane's start", () => {
  it("skips acknowledgement-only publications but refreshes direct selectors and action targets", () => {
    const { orchestrator, machine, machineMoved, store } = orchestratorOver(ONE);
    const starts: NonNullable<Snapshot["starts"]> = {
      page: 1,
      seq: 1, runningTeams: {}, teams: {
        "team-1": { suspend: { take: [], skip: ["stopped"] }, resume: { take: [], skip: ["running"] } },
      },
      panes: { "pane-1": {
        run: 7, status: { kind: "exited" }, cause: "exited",
        actions: { canWake: false, suspendBlock: "stopped", canStop: false, restart: null },
        missingDir: null, failedBuild: null, wakeFailed: null, occupied: null, permit: null,
      } },
    };
    const source: Snapshot = { ...OPEN, starts, gates: {} };
    let current = structuredClone(source);
    machine.snapshot = () => current;
    const send = () => {
      current = structuredClone(source);
      machineMoved();
    };
    send();
    const first = orchestrator.getView();
    const heard = vi.fn();
    const unsubscribe = orchestrator.subscribe(heard);
    const reads = vi.spyOn(store, "getSnapshot");
    for (let i = 0; i < 10; i++) {
      starts.seq++;
      starts.panes["pane-1"].permit = i;
      source.operations = { begunBelow: i, open: [] };
      send();
    }
    expect(heard).not.toHaveBeenCalled();
    expect(reads).not.toHaveBeenCalled();
    expect(orchestrator.getView()).toBe(first);
    const changed = () => {
      const before = orchestrator.getView();
      heard.mockClear();
      send();
      expect(heard).toHaveBeenCalledOnce();
      expect(orchestrator.getView()).not.toBe(before);
    };
    starts.panes["pane-1"].status = { kind: "stopping" };
    changed();
    expect(orchestrator.reachOf("pane-1")).toEqual({ kind: "stopping" });
    source.gates["team-1"] = { addMember: { kind: "busy" }, close: null, retry: null };
    changed();
    starts.teams["team-1"].suspend.skip = ["settling"];
    changed();
    expect(orchestrator.teamActs("ws-1", "team-1")?.suspend.skip).toEqual(["settling"]);
    const target = starts.panes["pane-1"].actions;
    target.restart = { instance: "ws-1#1", run: 7, input: 1, slot: { kind: "empty" }, conversation: null, canResume: false };
    changed();
    target.restart.input++;
    changed();
    target.restart.slot = { kind: "live", open: { op: 1, index: 0 }, session: 8 };
    target.restart.conversation = { agent: "claude", session: "a" };
    changed();
    heard.mockClear();
    send();
    expect(heard).not.toHaveBeenCalled();
    target.restart.slot.open.index++;
    changed();
    target.restart.slot.session++;
    changed();
    target.restart.conversation.session = "b";
    changed();
    starts.runningTeams["team-1"] = ["pane-1"];
    changed();
    starts.runningTeams = { "team-2": ["pane-1"] };
    changed();
    source.starts = null;
    changed();
    expect(orchestrator.reachOf("pane-1")).toBeNull();
    unsubscribe();
  });

  it("drops the last pane's controls when its team remains and there are no notes", () => {
    const { orchestrator, machine, machineMoved, store } = orchestratorOver(ONE);
    machine.snapshot = () => ({
      ...OPEN,
      starts: { page: 1, seq: 1, teams: {}, runningTeams: {}, panes: { "pane-1": {
        run: 1, status: { kind: "exited" }, cause: "exited",
        actions: { canWake: false, suspendBlock: "stopped", canStop: false, restart: null },
        missingDir: null, failedBuild: null, wakeFailed: null, occupied: null, permit: null,
      } } },
    });
    machineMoved();
    expect(orchestrator.getView().paneActions["pane-1"]).toBeDefined();
    const ws = ONE.workspaces[0];
    store.dispatch({ type: "hydrate", state: { ...ONE, workspaces: [{ ...ws, panes: [] }] } });
    expect(store.getSnapshot().workspaces[0].teams).toBe(ws.teams);
    expect(orchestrator.getView().paneActions).toEqual({});
  });

  it("uses the machine's suspension gate even when the deck has no idle marker", async () => {
    const { orchestrator, machine } = orchestratorOver(ONE);
    machine.snapshot = () => ({
      ...OPEN,
      starts: { page: 1, teams: { "team-1": { suspend: { take: [], skip: ["stopped"] }, resume: { take: [], skip: ["running"] } } }, runningTeams: {}, seq: 1, panes: { "pane-1": {
        run: 7, status: { kind: "exited" }, cause: "exited", actions: { canWake: false, suspendBlock: "stopped", canStop: false, restart: null },
        missingDir: null, failedBuild: null, wakeFailed: null, occupied: null, permit: null,
      } } },
    });
    expect(orchestrator.canSuspend("pane-1")).toBe(false);
    expect(orchestrator.teamActs("ws-1", "team-1")?.suspend).toEqual({ take: [], skip: ["stopped"] });
    expect(await orchestrator.suspend("ws-1", "pane-1")).toEqual({ kind: "blocked", why: "stopped" });
  });

  it("is the machine's alone: a pane on screen with nothing holding it down is neither measured nor opened by the page by itself", async () => {
    const { store, size, sessions, asked } = orchestratorOver(ONE);
    await flush();
    size.moved();
    store.dispatch({ type: "renameTeam", wsId: "ws-1", teamId: "team-1", name: "renamed" });
    await flush();
    expect(asked()).toEqual([]);
    expect(sessions.acquire).not.toHaveBeenCalled();
  });
});

describe("a pane's wake", () => {
  it("is offered on its card only where the machine would take it — none before it says", () => {
    const { orchestrator, machine, machineMoved } = orchestratorOver(ONE);
    // No start view of the pane yet: the card offers nothing, as the
    // team's Resume does not.
    expect(orchestrator.getView().paneActions["pane-1"]).toBeUndefined();
    // Nor for a parked pane the deck loads only after, until the machine
    // says it would take its wake.
    const empty = orchestratorOver(deckState({ workspaces: [], activeId: "" }));
    const ws = teamedWorkspace("ws-1", ["pane-1"]);
    const parked = { ...ws, panes: ws.panes.map((pane) => ({ ...pane, idle: { reason: "parked" as const } })) };
    empty.store.dispatch({ type: "hydrate", state: deckState({ workspaces: [parked], activeId: "ws-1" }) });
    expect(empty.orchestrator.getView().paneActions["pane-1"]).toBeUndefined();
    empty.machine.snapshot = () => ({
      ...OPEN,
      starts: { page: 1, teams: {}, runningTeams: {}, seq: 1, panes: { "pane-1": { run: null, status: { kind: "stopped" }, cause: "parked", actions: { canWake: true, suspendBlock: "stopped", canStop: false, restart: null }, missingDir: null, failedBuild: null, wakeFailed: null, occupied: null, permit: null } } },
    });
    empty.machineMoved();
    expect(empty.orchestrator.getView().paneActions["pane-1"]?.canWake).toBe(true);
    const offered = (canWake: boolean) => {
      machine.snapshot = () => ({
        ...OPEN,
        starts: { page: 1, teams: {}, runningTeams: {}, seq: 1, panes: { "pane-1": { run: null, status: { kind: "stopped" }, cause: "parked", actions: { canWake, suspendBlock: "stopped", canStop: false, restart: null }, missingDir: null, failedBuild: null, wakeFailed: null, occupied: null, permit: null } } },
      });
      machineMoved();
      return orchestrator.getView().paneActions["pane-1"]?.canWake;
    };
    expect(offered(false)).toBe(false);
    expect(offered(true)).toBe(true);
  });
});

describe("a plan the machine holds as failed", () => {
  it("is offered on its card by its attempt and the build that failed, while its retry is offered", () => {
    const { orchestrator, machine, machineMoved } = orchestratorOver(ONE);
    const held = (cause: "planFailed" | "exited") => {
      machine.snapshot = () => ({
        ...OPEN,
        starts: { page: 1, teams: {}, runningTeams: {}, seq: 1, panes: { "pane-1": { run: 4, status: { kind: "failed-to-start" }, cause, actions: { canWake: false, suspendBlock: "stopped", canStop: false, restart: null }, missingDir: null, failedBuild: cause === "planFailed" ? { op: 9, index: 0 } : null, wakeFailed: null, occupied: null, permit: null } } },
      });
      machineMoved();
      return orchestrator.getView().planFailed["pane-1"];
    };
    expect(held("planFailed")).toEqual({ run: 4, build: { op: 9, index: 0 } });
    expect(held("exited")).toBeUndefined();
  });
});

describe("a card's Try again and Leave it", () => {
  it("ask the machine for the attempt the card showed, whatever its start view shows since", async () => {
    const { orchestrator, machine } = orchestratorOver(ONE);
    machine.snapshot = () => ({
      ...OPEN,
      starts: { page: 1, teams: {}, runningTeams: {}, seq: 1, panes: { "pane-1": { run: 7, status: { kind: "exited" }, cause: "occupied", actions: { canWake: false, suspendBlock: "stopped", canStop: false, restart: null }, missingDir: null, failedBuild: null, wakeFailed: null, occupied: "live", permit: null } } },
    });
    orchestrator.retryPlanBuild("pane-1", { run: 4, build: { op: 9, index: 0 } });
    orchestrator.dismissOccupied("pane-1", 4);
    await flush();
    expect(machine.send.mock.calls.map(([intent]) => intent)).toEqual([
      { kind: "retryPlan", workspace: "ws-1", pane: "pane-1", run: 4, failedBuild: { op: 9, index: 0 } },
      { kind: "dismissOccupied", workspace: "ws-1", pane: "pane-1", run: 4 },
    ]);
  });
});

describe("a wake by request that failed", () => {
  /** pane-1, parked, its agent's resume hook throwing — its plan asked for
   * by the machine's command for attempt 4, and the card read as the
   * machine's start view says. */
  async function failedBuild(options: { takenBack?: boolean } = {}) {
    const ws = teamedWorkspace("ws-1", ["pane-1"]);
    const parked = { ...ws, panes: ws.panes.map((pane) => ({ ...pane, idle: { reason: "parked" as const } })) };
    let taken = false;
    const throwing = agentContribution({
      id: "claude",
      hooks: {
        "resume.plan": () => {
          // Taken back while its hook ran, if the test says so.
          taken = options.takenBack === true;
          throw new Error("the transcript store moved");
        },
      },
    });
    const run = orchestratorOver(deckState({ workspaces: [parked], activeId: "ws-1" }), undefined, throwing);
    const { orchestrator, machine, machineMoved } = run;
    machine.due = () => !taken;
    const facts = orchestrator.startFacts.current();
    const pane = facts.panes["pane-1"];
    const target = { workspace: "ws-1", instance: pane.instance, pane: "pane-1", run: 4, input: pane.input };
    const resume: Cmd = { kind: "preparePlan", target, mode: { kind: "resume", source: { agent: "claude", session: "s-1" }, origin: "manual", retry: false }, cwd: "/tmp" };
    const carried = await orchestrator.runState.runState.carry({ id: { op: 4, index: 1 }, owner: "runState", cmd: resume });
    const held = (attempt: number, wakeFailed: WakeFailure | null) => {
      machine.snapshot = () => ({
        ...OPEN,
        starts: { page: 1, teams: {}, runningTeams: {}, seq: facts.seq, panes: { "pane-1": { run: attempt, status: { kind: "stopped" }, cause: "parked", actions: { canWake: true, suspendBlock: "stopped", canStop: false, restart: null }, missingDir: null, failedBuild: null, wakeFailed, occupied: null, permit: null } } },
      });
      machineMoved();
      return orchestrator.getView().wakeFailed["pane-1"];
    };
    return { ...run, carried, held };
  }

  it("is said on its card while the machine holds it so, in the words its own attempt's build gave — and no more once it is not", async () => {
    const { carried, held } = await failedBuild();
    expect(carried).toEqual({ kind: "start", result: { kind: "prepared", result: { kind: "failed" } } });
    // Put back down, the attempt whose build failed: its own why.
    expect(held(4, "plan")).toContain("the transcript store moved");
    // Another attempt's plan that failed is not said in this one's words;
    // nor is its folder that could not be looked at, or was gone.
    const another = held(5, "plan");
    expect(another).toBeDefined();
    expect(another).not.toContain("the transcript store moved");
    expect(held(4, "folder")).toBe(wakeFailedText("folder", null));
    expect(held(4, "folderGone")).toBe(wakeFailedText("folderGone", null));
    // Asked for again: nothing failed.
    expect(held(6, null)).toBeUndefined();
  });

  it("is not said in the words of an earlier ask's build once the person asks again — the same attempt failing another way", async () => {
    const { orchestrator, held } = await failedBuild();
    expect(held(4, "plan")).toContain("the transcript store moved");
    // Asked again; the machine wakes it under the same attempt, and its
    // plan fails with no why this time.
    await orchestrator.resume("ws-1", "pane-1");
    const again = held(4, "plan");
    expect(again).toBeDefined();
    expect(again).not.toContain("the transcript store moved");
  });

  it("is not said in the words of a build whose command was taken back while it ran", async () => {
    const { carried, held } = await failedBuild({ takenBack: true });
    expect(carried).toMatchObject({ kind: "start", result: { kind: "stale" } });
    const said = held(4, "plan");
    expect(said).toBeDefined();
    expect(said).not.toContain("the transcript store moved");
  });
});

describe("a process's end", () => {
  const PLAN: CommandId = { op: 4, index: 1 };
  const OPENED: CommandId = { op: 4, index: 3 };

  /** pane-1, parked — nothing of the page's own starts it — opened by the
   * machine's own steps under permit 11, its plan fresh. */
  async function openedByTheMachine({ agent, planned, opening }: { agent?: AgentContribution; planned?: ModelChoice; opening?: ModelChoice } = {}) {
    const ws = teamedWorkspace("ws-1", ["pane-1"]);
    const run = orchestratorOver(deckState({ workspaces: [{ ...ws, panes: ws.panes.map((pane) => ({ ...pane, idle: { reason: "parked" as const } })) }], activeId: "ws-1" }), undefined, agent);
    const facts = run.orchestrator.startFacts.current();
    const pane = facts.panes["pane-1"];
    run.machine.snapshot = () => ({
      ...OPEN,
      starts: { page: 1, teams: {}, runningTeams: {}, seq: facts.seq, panes: { "pane-1": { run: 4, status: { kind: "starting" }, cause: "ready", actions: { canWake: false, suspendBlock: null, canStop: true, restart: null }, missingDir: null, failedBuild: null, wakeFailed: null, occupied: null, permit: 11 } } },
    });
    const target = { workspace: "ws-1", instance: pane.instance, pane: "pane-1", run: 4, input: pane.input };
    const carry = (id: CommandId, cmd: Cmd) => run.orchestrator.runState.runState.carry({ id, owner: "runState", cmd });
    expect(await carry(PLAN, { kind: "preparePlan", target, mode: { kind: "fresh", ...(planned && { choice: planned }) }, cwd: "/tmp" })).toEqual({
      kind: "start",
      result: { kind: "prepared", result: { kind: "ready", plan: PLAN } },
    });
    const open: Cmd = { kind: "openPane", target, plan: PLAN, mode: { kind: "fresh", ...(opening && { choice: opening }) }, permit: 11, owner: { kind: "pane", pane: "pane-1" }, dir: "/tmp", cols: 100, rows: 30, epoch: pane.sizeEpoch };
    expect(await carry(OPENED, open)).toEqual({ kind: "start", result: { kind: "handedOff", open: OPENED } });
    expect(run.sessions.acquire).toHaveBeenCalledWith("pane-1", expect.objectContaining({ command: "claude", cwd: "/tmp", cols: 100, rows: 30 }), {
      permit: 11,
      owner: { kind: "pane", pane: "pane-1" },
      open: OPENED,
    });
    return run;
  }

  it("opens with the model the open names and the one the plan says, never one for the other", async () => {
    const planned = { id: "planned", effort: "high" };
    const said = { choice: { id: "said" }, via: "process" as const };
    const opening = { id: "opening", effort: "low" };
    const heard = vi.fn();
    const agent = agentContribution({
      id: "claude",
      hooks: { "spawn.plan": (input, output) => { heard(input.modelChoice); output.modelDelivery = said; } },
    });
    const { sessions } = await openedByTheMachine({ agent, planned, opening });
    expect(heard).toHaveBeenCalledExactlyOnceWith(planned);
    expect(sessions.acquire.mock.calls[0][1]).toMatchObject({ modelChoice: opening, modelDelivery: said });

    const plain = await openedByTheMachine();
    expect(plain.sessions.acquire.mock.calls[0][1]).not.toHaveProperty("modelChoice");
    expect(plain.sessions.acquire.mock.calls[0][1]).not.toHaveProperty("modelDelivery");
  });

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
