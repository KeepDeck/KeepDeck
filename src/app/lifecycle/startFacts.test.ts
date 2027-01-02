import { afterEach, describe, expect, it, vi } from "vitest";
import type { Pane, PaneIdle, TeamLocation, Project } from "../../domain/deck";
import { teamsOf } from "../../domain/deck";
import { createProjectInstance } from "../../domain/projectInstance";
import { deckState, teamedProject } from "../../domain/deck/reducer.testSupport";
import type { CommandId } from "../../ipc/generated/lifecycle/CommandId";
import type { StartFacts } from "../../ipc/generated/lifecycle/StartFacts";
import { firstSizeKey } from "../../presentation/stage/frameKey";
import { createDeckActions } from "../deckActions";
import { createDeckStore } from "../deckStore";
import type { PaneSessionState } from "../ptyManager";
import { conversationOf, createStartFacts, createStartFactsSender, sameFact, slotOf, startIdleOf, type StartFactsSources } from "./startFacts";

const OPEN: CommandId = { op: 4, index: 0 };
const PLAN: CommandId = { op: 3, index: 0 };

const pane = (extra: Partial<Pane> = {}): Pane => ({ id: "pane-1", agentType: "claude", team: { teamId: "team-1", role: "lead", roleId: null }, ...extra });

describe("a pane's facts, as the machine reads them", () => {
  it("reads each marker as it is held, and what a wake rose from with it", () => {
    const idles: [PaneIdle | undefined, unknown][] = [
      [undefined, { kind: "ready" }],
      [{ reason: "parked" }, { kind: "parked" }],
      [{ reason: "suspended", at: "2026-12-01T10:00:00Z" }, { kind: "suspended", at: "2026-12-01T10:00:00Z" }],
      [{ reason: "waking", origin: "restore" }, { kind: "waking", origin: "restore", from: null }],
      [{ reason: "waking", origin: "manual", from: { reason: "parked" } }, { kind: "waking", origin: "manual", from: { kind: "parked" } }],
      [
        { reason: "waking", origin: "manual", from: { reason: "suspended", at: "2026-12-01T10:00:00Z" } },
        { kind: "waking", origin: "manual", from: { kind: "suspended", at: "2026-12-01T10:00:00Z" } },
      ],
    ];
    for (const [idle, read] of idles) expect(startIdleOf(idle)).toEqual(read);
  });

  it("names the conversation a pane comes back to by its agent — none for a remote one", () => {
    const session = { id: "s-1", boundAt: "2026-12-01T10:00:00Z" };
    expect(conversationOf(pane({ session }))).toEqual({ agent: "claude", session: "s-1" });
    expect(conversationOf(pane())).toBeNull();
    expect(conversationOf(pane({ session, location: { kind: "remote", endpoint: "http://vps" } }))).toBeNull();
  });

  it("shows a process only as the launch the machine opened it under — one it did not open is no launch of its own", () => {
    const states: [PaneSessionState, unknown][] = [
      [{ kind: "none" }, { kind: "empty" }],
      [{ kind: "starting" }, { kind: "starting", open: OPEN }],
      [{ kind: "live", session: 21 }, { kind: "live", open: OPEN, session: 21 }],
      [{ kind: "exited", code: 1, session: 21 }, { kind: "exited", open: OPEN, session: 21 }],
      [{ kind: "exited", code: null, session: null }, { kind: "exited", open: OPEN, session: null }],
      [{ kind: "failed", message: "no such file" }, { kind: "failed", open: OPEN }],
    ];
    for (const [state, slot] of states) expect(slotOf(state, OPEN)).toEqual(slot);
    expect(slotOf({ kind: "live", session: 21 }, null)).toEqual({ kind: "empty" });
  });

  it("compares facts by what they hold, not by the order they were built in", () => {
    expect(sameFact({ kind: "waking", origin: "manual", from: null }, { from: null, origin: "manual", kind: "waking" })).toBe(true);
    expect(sameFact({ kind: "waking", origin: "manual", from: null }, { kind: "waking", origin: "restore", from: null })).toBe(false);
  });
});

/** A deck of `ws-1` holding pane-1 and pane-2, and the sources a set is made
 * of — each settable. */
function rig() {
  const store = createDeckStore(deckState({ projects: [teamedProject("ws-1", ["pane-1", "pane-2"])], activeId: "ws-1" }));
  const actions = createDeckActions(store);
  let changed = () => {};
  let resize = () => {};
  let processChanged = (_id: string) => {};
  const world = {
    changed: () => changed(),
    resize: () => resize(),
    process: (id: string) => processChanged(id),
    catalogReady: true,
    contextReady: true,
    agents: new Map([["claude", { supportsResume: true }]]),
    pluginInputs: new Map<string, unknown>(),
    sizes: new Map<string, string>(),
    plans: new Map<string, CommandId>(),
    slots: new Map<string, PaneSessionState>(),
    opens: new Map<string, CommandId>(),
  };
  const sources: StartFactsSources = {
    deck: store,
    catalogReady: () => world.catalogReady,
    agents: () => world.agents,
    contextReady: () => world.contextReady,
    planInputs: (agent) => world.pluginInputs.get(agent),
    sizeKey: vi.fn((_project: Project, p: Pane) => world.sizes.get(p.id) ?? ""),
    planOf: (id) => world.plans.get(id) ?? null,
    slot: (id) => world.slots.get(id) ?? { kind: "none" },
    opened: (id) => world.opens.get(id) ?? null,
    subscribe(listener, process, deck, resized) {
      resize = resized;
      changed = listener;
      processChanged = process;
      return store.subscribe(deck);
    },
  };
  const facts = createStartFacts(sources);
  /** Change pane-1 as the deck holds it. */
  const change = (edit: (p: Pane) => Pane) => {
    const now = store.getSnapshot();
    actions.hydrate({ ...now, projects: now.projects.map((project) => ({ ...project, panes: project.panes.map((p) => (p.id === "pane-1" ? edit(p) : p)) })) });
  };
  const one = () => facts.current().panes["pane-1"];
  return { store, actions, world, facts, change, one, sources };
}

describe("the page's start facts", () => {
  it("renumbers the current page's own roots once above the previous page without changing old sets", () => {
    const { facts, change, store } = rig();
    const first = facts.current();
    const listener = vi.fn();
    facts.subscribe(listener);
    facts.resumeAfter(80);
    const resumed = facts.current();
    expect(first.seq).toBeLessThan(80);
    expect(resumed).toEqual({ ...first, seq: 81 });
    expect(resumed.projects).toEqual(Object.fromEntries(store.projectRoots()));
    facts.resumeAfter(60);
    expect(facts.current()).toBe(resumed);
    expect(listener).toHaveBeenCalledOnce();
    change(p => ({ ...p, agentType: "codex" }));
    expect(facts.seq()).toBe(82);
    facts.dispose();
  });

  it("drops the last team when its project also changes position", () => {
    const { actions, store, facts } = rig();
    const project = store.getSnapshot().projects[0];
    const other: Project = { ...project, id: "ws-2", instance: createProjectInstance(), panes: [], teams: undefined };
    actions.hydrate({ ...store.getSnapshot(), projects: [other, project] });
    expect(facts.current().projects[project.id].teams).toHaveProperty("team-1");
    actions.hydrate({ ...store.getSnapshot(), projects: [{ ...project, panes: [], teams: undefined }] });
    expect(facts.current().projects[project.id].teams).toEqual({});
  });

  it("records a team's reattachment without changing its project assignment", () => {
    const { actions, store, facts } = rig();
    const project = store.getSnapshot().projects[0];
    const team = teamsOf(project)[0];
    const move = (cwd: string) => actions.hydrate({
      ...store.getSnapshot(),
      projects: [{ ...project, teams: [{ ...team, location: { kind: "attached", cwd } }] }],
    });
    move("/wt");
    const before = facts.current().projects[project.id];
    move("/other");
    move("/wt");
    const after = facts.current().projects[project.id];
    expect(after.assignedAt).toBe(before.assignedAt);
    expect(after.teams[team.id].assignedAt).toBeGreaterThan(before.teams[team.id].assignedAt);

    // What ties the team to the project can change at the same path.
    actions.hydrate({
      ...store.getSnapshot(),
      projects: [{
        ...project, folders: [...project.folders, { id: "second", path: "/wt" }],
        teams: [{ ...team, source: { folderId: "second" }, location: { kind: "attached", cwd: "/wt" } }],
      }],
    });
    const main = facts.current().projects[project.id].teams[team.id];
    expect(main.source).toEqual({ folderId: "second" });
    expect(main.assignedAt).toBeGreaterThan(after.teams[team.id].assignedAt);
  });

  it("keeps each folder's stamp across archive and restore, and gives a folder that returns a new one", () => {
    const { actions, store, facts } = rig();
    const archived: Project = {
      ...store.getSnapshot().projects[0], panes: [], teams: [],
      folders: [{ id: "first", path: "/a" }, { id: "second", path: "/b" }],
      archived: { phase: "archived", at: "t" },
    };
    const land = (project: Project) => actions.hydrate({ ...store.getSnapshot(), projects: [project], activeId: "" });
    const live = { ...archived, archived: undefined };
    land(live);
    const first = facts.current().projects[archived.id];
    land(archived);
    expect(facts.current()).toMatchObject({ active: null, panes: {} });
    expect(facts.current().projects[archived.id]).toMatchObject({
      instance: archived.instance, archived: true, teams: {}, folders: first.folders,
    });
    expect(store.projectRoots().size).toBe(0);
    land(live);
    const restored = facts.current().projects[archived.id];
    expect(restored.archived).toBeUndefined();
    expect(restored.folders).toEqual(first.folders);
    expect(store.projectRoots().get(archived.id)?.assignedAt).toBeGreaterThan(first.assignedAt);
    land(archived);
    land({ ...archived, folders: [{ id: "second", path: "/b" }] });
    land(archived);
    const returned = facts.current().projects[archived.id];
    expect(returned.folders.second).toEqual(first.folders.second);
    expect(returned.folders.first).toMatchObject({ cwd: "/a" });
    expect(returned.folders.first.assignedAt).toBeGreaterThan(restored.assignedAt);
  });

  it("moves no stamp, team or pane when folders only change places, whether their teams share a repository or not", () => {
    const { actions, store, facts } = rig();
    const project = store.getSnapshot().projects[0];
    const [team] = teamsOf(project);
    const tree = (checkout: string) => ({ folderId: "a", registration: { checkout, admin: `${checkout}0` } });
    const a = { id: "a", path: "/a" };
    const b = { id: "b", path: "/b" };
    const land = (folders: Project["folders"]) => actions.hydrate({
      ...store.getSnapshot(),
      projects: [{
        ...project, folders, teams: [
          { ...team, source: tree("1:3"), location: { kind: "attached", cwd: "/wt/one" } },
          { id: "team-two", name: "two", source: tree("1:5"), location: { kind: "attached", cwd: "/wt/two" } },
          { id: "team-b", name: "b", source: { folderId: "b" }, location: { kind: "attached", cwd: "/b" } },
        ],
      }],
    });
    land([a, b]);
    const { projects, panes } = facts.current();
    land([b, a]);
    expect(facts.current().projects).toEqual(projects);
    expect(facts.current().panes).toEqual(panes);
  });

  it("distinguishes a return to the same folder before an empty project is sent again", () => {
    const { actions, store, facts } = rig();
    const empty: Project = { ...store.getSnapshot().projects[0], folders: [{ id: "root", path: "/a" }], panes: [], teams: [] };
    const land = (project: Project) => actions.hydrate({ ...store.getSnapshot(), projects: [project] });
    land(empty);
    const first = facts.current();
    const before = first.projects[empty.id];
    expect(first.panes).toEqual({});
    expect(before).toMatchObject({ instance: empty.instance, folders: { root: { cwd: "/a" } } });
    land({ ...empty, name: "Renamed" });
    expect(facts.current().projects[empty.id]).toEqual(before);
    land({ ...empty, folders: [{ id: "root", path: "/a" }, { id: "second", path: "/b" }] });
    const added = facts.current().projects[empty.id];
    expect(added).toMatchObject(before);
    expect(added.folders.second.assignedAt).toBeGreaterThan(before.folders.root.assignedAt);
    land({ ...empty, folders: [{ id: "root", path: "/b" }] });
    land(empty);
    const returned = facts.current().projects[empty.id];
    expect(returned.assignedAt).toBe(before.assignedAt);
    expect(returned.folders.root.assignedAt).toBeGreaterThan(before.folders.root.assignedAt);
    expect(returned.instance).toBe(before.instance);
    expect(first.projects[empty.id]).toEqual(before);
    land({ ...empty, folders: [{ id: "replacement", path: "/a" }] });
    expect(facts.current().projects[empty.id].folders.replacement.assignedAt).toBeGreaterThan(returned.folders.root.assignedAt);
    land({ ...empty, instance: createProjectInstance() });
    expect(facts.current().projects[empty.id].instance).not.toBe(returned.instance);
  });

  it("makes one whole set of every pane the deck holds, numbered anew only when what it holds moves", () => {
    const { store, world, facts, one, sources } = rig();
    const first = facts.current();
    expect(first).toMatchObject({ seq: 1, deckRev: store.revision(), active: "ws-1", catalogReady: true, contextReady: true });
    expect(Object.keys(first.panes)).toEqual(["pane-1", "pane-2"]);
    expect(one()).toMatchObject({
      project: "ws-1",
      instance: store.getSnapshot().projects[0].instance,
      team: "team-1",
      agent: "claude",
      available: true,
      supportsResume: true,
      remote: false,
      cwd: "/tmp",
      idle: { kind: "ready" },
      conversation: null,
      input: 0,
      sizeEpoch: 0,
      plan: null,
      slot: { kind: "empty" },
    });
    // The checks around each await must not remeasure the deck.
    vi.mocked(sources.sizeKey).mockClear();
    expect(facts.sizeEpoch("pane-1")).toBe(0);
    expect(facts.localCwd("pane-1")).toBe("/tmp");
    expect(facts.names({ project: "ws-1", instance: first.panes["pane-1"].instance, pane: "pane-1", run: 1, input: 0 })).toBe(true);
    expect(sources.sizeKey).not.toHaveBeenCalled();
    expect(facts.current()).toBe(first);
    expect(facts.seq()).toBe(1);

    world.plans.set("pane-1", PLAN);
    world.slots.set("pane-1", { kind: "starting" });
    world.opens.set("pane-1", OPEN);
    world.changed();
    world.agents.clear();
    world.changed();
    const next = facts.current();
    expect(next.seq).toBe(2);
    expect(next.panes["pane-1"]).toMatchObject({ available: false, supportsResume: false, plan: PLAN, slot: { kind: "starting", open: OPEN } });
  });

  it("matches full refreshes through local changes, clearing, resize, removal and recreation", () => {
    const { actions, store, world, facts, sources, change } = rig();
    let moves = 0;
    vi.mocked(sources.sizeKey).mockImplementation((project, pane) =>
      firstSizeKey(project, store.getSnapshot().viewByProject[project.id], pane.team.teamId, null, moves));
    let force = () => {};
    const full = createStartFacts({ ...sources, subscribe(global, _process, _deck, resize) {
      force = () => { global(); resize(); };
      return () => {};
    } });
    const check = () => {
      force();
      expect(facts.current()).toEqual(full.current());
    };
    check();
    world.opens.set("pane-1", OPEN);
    world.slots.set("pane-1", { kind: "live", session: 8 });
    world.process("pane-1");
    check();
    world.plans.set("pane-2", PLAN);
    world.process("pane-2");
    change((p) => ({ ...p, session: { id: "s-1", boundAt: "2026-12-01T10:00:00Z" } }));
    check();
    for (const owner of [facts, full]) owner.clearing("pane-1", { agent: "claude", session: "s-1" });
    change(({ session: _session, ...p }) => p);
    check();
    const before = store.getSnapshot();
    actions.hydrate({ ...before, projects: before.projects.map((project) => ({ ...project, panes: [...project.panes].reverse() })) });
    check();
    expect(facts.sizeEpoch("pane-2")).toBe(1);
    const reordered = store.getSnapshot();
    actions.hydrate({ ...reordered, viewByProject: { "ws-1": { minimized: ["pane-1"] } } });
    check();
    expect(facts.sizeEpoch("pane-2")).toBe(2);
    moves++;
    world.resize();
    check();
    const deck = store.getSnapshot();
    actions.hydrate({ ...deck, projects: [], activeId: "" });
    check();
    actions.hydrate(deck);
    check();
    full.dispose();
    facts.dispose();
  });

  it("skips measurement on pane selection and catalog updates", () => {
    const { actions, facts, sources, world } = rig();
    const sent = facts.current();
    vi.mocked(sources.sizeKey).mockClear();
    actions.selectPane("ws-1", "pane-1");
    expect(facts.current().deckRev).toBeGreaterThan(sent.deckRev);
    world.agents.clear();
    world.changed();
    expect(facts.pane("pane-1")?.available).toBe(false);
    expect(sources.sizeKey).not.toHaveBeenCalled();
  });

  it("publishes changed rows after an interrupted measurement", () => {
    const { facts, sources, world } = rig();
    const sent = facts.current();
    world.sizes.set("pane-1", "changed");
    vi.mocked(sources.sizeKey).mockReturnValueOnce("changed").mockImplementationOnce(() => { throw new Error("interrupted"); });
    world.resize();
    expect(() => facts.current()).toThrow("interrupted");
    expect(facts.current().seq).toBe(sent.seq + 1);
    expect(facts.current().panes["pane-1"].sizeEpoch).toBe(1);
    expect(sent.panes["pane-1"].sizeEpoch).toBe(0);
  });

  it("coalesces terminal and plan changes without remeasuring or rewriting a sent snapshot", () => {
    const { facts, sources, world } = rig();
    const sent = facts.current();
    vi.mocked(sources.sizeKey).mockClear();
    world.plans.set("pane-1", PLAN);
    world.opens.set("pane-1", OPEN);
    world.slots.set("pane-1", { kind: "live", session: 8 });
    world.process("pane-1");
    world.process("pane-1");
    expect(facts.seq()).toBe(sent.seq + 1);
    expect(facts.pane("pane-1")?.slot).toMatchObject({ kind: "live", session: 8 });
    const latest = facts.current();
    expect(latest.panes["pane-2"]).toBe(sent.panes["pane-2"]);
    expect(sent.panes["pane-1"]).toMatchObject({ plan: null, slot: { kind: "empty" } });
    world.process("pane-1");
    expect(facts.current()).toBe(latest);
    expect(sources.sizeKey).not.toHaveBeenCalled();
  });

  it("reports a missing resume hook even while the installed agent can start fresh", () => {
    const { world, facts, one } = rig();
    const before = facts.seq();
    world.agents.set("claude", { supportsResume: false });
    world.changed();
    expect(one()).toMatchObject({ available: true, supportsResume: false });
    expect(facts.seq()).toBeGreaterThan(before);
  });

  it("moves a pane's input with what its plan is built from — not with its marker, its slot or its plan", () => {
    const { world, facts, change, one } = rig();
    expect(one().input).toBe(0);
    change((p) => ({ ...p, idle: { reason: "parked" } }));
    world.plans.set("pane-1", PLAN);
    world.slots.set("pane-1", { kind: "live", session: 21 });
    world.opens.set("pane-1", OPEN);
    world.changed();
    expect(one().input).toBe(0);
    change((p) => ({ ...p, yolo: true }));
    expect(one().input).toBe(1);
    change((p) => ({ ...p, session: { id: "s-1", boundAt: "2026-12-01T10:00:00Z" } }));
    expect(one().input).toBe(2);
    change((p) => ({ ...p, agentType: "codex" }));
    expect(one().input).toBe(3);
    // Its neighbour's moves are not its own.
    expect(facts.current().panes["pane-2"].input).toBe(0);
    // What of its agent's plugin the plan reads — its contribution, its
    // settings — moves it; another agent's does not.
    world.pluginInputs.set("codex", { contribution: 2, settings: { model: "o" } });
    world.changed();
    expect(one().input).toBe(4);
    world.pluginInputs.set("claude", { contribution: 5, settings: {} });
    world.changed();
    expect(one().input).toBe(4);
    expect(facts.current().panes["pane-2"].input).toBe(1);
    change((p) => ({ ...p, modelChoice: { id: "alpha" } }));
    expect(one()).toMatchObject({ choice: { id: "alpha" }, input: 5 });
    change((p) => ({ ...p, modelChoice: { id: "alpha", effort: "high" } }));
    expect(one()).toMatchObject({ choice: { id: "alpha", effort: "high" }, input: 6 });
  });

  it("retires a pending plan when the seat or the role at the same address changes", () => {
    const { change, facts, one } = rig();
    const before = one().input;
    change((p) => ({ ...p, team: { ...p.team, roleId: "chief" } }));
    expect(one().input).toBe(before + 1);
    change((p) => ({ ...p, team: { ...p.team, role: "impl-2", roleId: null } }));
    expect(one().input).toBe(before + 2);
    change((p) => ({ ...p, team: { ...p.team, role: "impl-3" } }));
    expect(one().input).toBe(before + 3);
    expect(facts.current().panes["pane-2"].input).toBe(0);
  });

  it("does not move a pane's input for its team's folder coming in where it had none — only for a move of the folder, or of what its plan is built from", () => {
    const { store, actions, world, one } = rig();
    const at = (location: TeamLocation) => {
      const now = store.getSnapshot();
      actions.hydrate({ ...now, projects: now.projects.map((project) => ({ ...project, teams: (project.teams ?? []).map((team) => ({ ...team, location })) })) });
    };
    const making: TeamLocation = { kind: "provisioning", intent: { repo: "/repo", path: "/repo/wt", index: 1 } };
    at(making);
    expect(one().cwd).toBeNull();
    const before = one().input;
    at({ kind: "attached", cwd: "/repo/wt", branch: "kd/wt" });
    expect(one()).toMatchObject({ cwd: "/repo/wt", input: before });

    at({ kind: "attached", cwd: "/repo/other" });
    expect(one().input).toBe(before + 1);
    at(making);
    expect(one().input).toBe(before + 2);
    // What its plan is built from moves while it has no folder: it moves,
    // and the folder coming in after does not move it again.
    world.pluginInputs.set("claude", { contribution: 1, settings: {} });
    world.changed();
    expect(one().input).toBe(before + 3);
    at({ kind: "attached", cwd: "/repo/wt" });
    expect(one()).toMatchObject({ cwd: "/repo/wt", input: before + 3 });
  });

  it("does not move a pane's input for the machine's own clearing of its conversation — only of that one", () => {
    const { facts, change, one } = rig();
    const bound = { id: "s-1", boundAt: "2026-12-01T10:00:00Z" };
    change((p) => ({ ...p, session: bound }));
    const before = one().input;
    facts.clearing("pane-1", { agent: "claude", session: "s-1" });
    change(({ session: _session, ...p }) => p);
    expect(one()).toMatchObject({ conversation: null, input: before });

    // A conversation cleared by anything else moves it.
    change((p) => ({ ...p, session: bound }));
    expect(one().input).toBe(before + 1);
    change(({ session: _session, ...p }) => p);
    expect(one().input).toBe(before + 2);

    // A clearing named for another conversation is not this one's.
    change((p) => ({ ...p, session: bound }));
    expect(one().input).toBe(before + 3);
    facts.clearing("pane-1", { agent: "claude", session: "s-0" });
    change(({ session: _session, ...p }) => p);
    expect(one().input).toBe(before + 4);
  });

  it("tells the machine a pane's binding — a remote one's too, which names no conversation — and moves no input with it", () => {
    const { change, one } = rig();
    expect(one().bound).toBe(false);
    const remote = { kind: "remote" as const, endpoint: "http://vps" };
    change((p) => ({ ...p, location: remote }));
    const before = one().input;
    change((p) => ({ ...p, session: { id: "s-1", boundAt: "2026-12-01T10:00:00Z" } }));
    expect(one()).toMatchObject({ conversation: null, bound: true, input: before });
    change(({ session: _session, ...p }) => p);
    expect(one()).toMatchObject({ conversation: null, bound: false, input: before });
  });

  it("moves a pane's size epoch with what its first size is measured from, and only its own", () => {
    const { world, facts, one } = rig();
    expect(one().sizeEpoch).toBe(0);
    world.sizes.set("pane-1", "tile-a");
    world.resize();
    expect(one().sizeEpoch).toBe(1);
    expect(one().sizeEpoch).toBe(1);
    world.sizes.set("pane-1", "tile-b");
    world.resize();
    expect(facts.sizeEpoch("pane-1")).toBe(2);
    expect(facts.sizeEpoch("pane-2")).toBe(0);
    expect(facts.sizeEpoch("pane-9")).toBeNull();
    // The epoch is not a plan input.
    expect(one().input).toBe(0);
  });

  it("names a step's pane only while it is that pane: its project's life and the inputs its plan is built from", () => {
    const { store, facts, change, one } = rig();
    const target = { project: "ws-1", instance: store.getSnapshot().projects[0].instance, pane: "pane-1", run: 7, input: one().input };
    expect(facts.names(target)).toBe(true);
    expect(facts.names({ ...target, instance: "another-life" })).toBe(false);
    expect(facts.names({ ...target, project: "ws-2" })).toBe(false);
    expect(facts.names({ ...target, pane: "pane-9" })).toBe(false);
    change((p) => ({ ...p, yolo: true }));
    expect(facts.names(target)).toBe(false);
    expect(facts.names({ ...target, input: one().input })).toBe(true);
  });
});

describe("sending the start facts", () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  function sender(taken: number | null) {
    vi.useFakeTimers();
    const made = { seq: 1 };
    const listeners = new Set<() => void>();
    const machine = { taken };
    const sent: number[] = [];
    const send = vi.fn((facts: StartFacts) => {
      sent.push(facts.seq);
      return Promise.resolve();
    });
    const current = vi.fn((): StartFacts => ({ seq: made.seq, deckRev: 0, active: null, catalogReady: true, contextReady: true, projects: {}, panes: {} }));
    const handle = createStartFactsSender({
      facts: { seq: () => made.seq, current },
      send,
      taken: () => machine.taken,
      subscribe(listener) {
        listeners.add(listener);
        return () => listeners.delete(listener);
      },
      warn: () => {},
      backoff: { firstMs: 100, maxMs: 400 },
    });
    /** Something a set is made of, or the machine's snapshot, moved. */
    const moved = async () => {
      for (const listener of [...listeners]) listener();
      await vi.advanceTimersByTimeAsync(0);
    };
    return { made, machine, sent, send, handle, moved, listeners, current };
  }

  it("sends nothing while the machine holds no facts of the page: the handshake brings the first set", async () => {
    const { made, sent, moved } = sender(null);
    made.seq = 4;
    await moved();
    await vi.advanceTimersByTimeAsync(10_000);
    expect(sent).toEqual([]);
  });

  it("sends the newest set one at a time, and the next only once the machine took the last or the wait ran out", async () => {
    const { made, machine, sent, moved, current } = sender(1);
    expect(sent).toEqual([]);
    made.seq = 2;
    await moved();
    expect(sent).toEqual([2]);
    // Newer sets while one is out: nothing more goes.
    made.seq = 3;
    await moved();
    made.seq = 4;
    await moved();
    expect(sent).toEqual([2]);
    // Taken: the newest goes, the ones between never.
    machine.taken = 2;
    await moved();
    expect(sent).toEqual([2, 4]);
    machine.taken = 4;
    await moved();
    await vi.advanceTimersByTimeAsync(10_000);
    expect(sent).toEqual([2, 4]);
    expect(current).toHaveBeenCalledTimes(2);
  });

  it("sends nothing while the last set is on its way, and the newest once it landed", async () => {
    const { made, machine, sent, send, moved } = sender(1);
    let land = () => {};
    send.mockImplementationOnce((facts: StartFacts) => {
      sent.push(facts.seq);
      return new Promise<void>((resolve) => (land = resolve));
    });
    made.seq = 2;
    await moved();
    expect(sent).toEqual([2]);
    // Taken before its send came back, a newer set made, a long wait.
    machine.taken = 2;
    made.seq = 3;
    await moved();
    await vi.advanceTimersByTimeAsync(10_000);
    expect(sent).toEqual([2]);
    land();
    await vi.advanceTimersByTimeAsync(0);
    expect(sent).toEqual([2, 3]);
  });

  it("sends a set again after the wait when its send failed: an answer lost is no take", async () => {
    const { made, sent, send, moved } = sender(1);
    send.mockImplementationOnce((facts: StartFacts) => {
      sent.push(facts.seq);
      return Promise.reject(new Error("the IPC failed"));
    });
    made.seq = 2;
    await moved();
    expect(sent).toEqual([2]);
    await vi.advanceTimersByTimeAsync(99);
    expect(sent).toEqual([2]);
    await vi.advanceTimersByTimeAsync(1);
    expect(sent).toEqual([2, 2]);
  });

  it("sends the newest set again while the machine does not take it, waiting longer each time up to the last", async () => {
    const { made, sent, moved } = sender(1);
    made.seq = 2;
    await moved();
    await vi.advanceTimersByTimeAsync(99);
    expect(sent).toEqual([2]);
    await vi.advanceTimersByTimeAsync(1);
    expect(sent).toEqual([2, 2]);
    made.seq = 3;
    await vi.advanceTimersByTimeAsync(200);
    expect(sent).toEqual([2, 2, 3]);
    await vi.advanceTimersByTimeAsync(400);
    expect(sent).toEqual([2, 2, 3, 3]);
    await vi.advanceTimersByTimeAsync(400);
    expect(sent).toEqual([2, 2, 3, 3, 3]);
  });

  it("makes one set of changes close together, and stops for good once disposed", async () => {
    const { made, sent, handle, moved, listeners } = sender(1);
    made.seq = 2;
    for (const listener of [...listeners]) listener();
    for (const listener of [...listeners]) listener();
    await vi.advanceTimersByTimeAsync(0);
    expect(sent).toEqual([2]);
    handle.dispose();
    made.seq = 3;
    await moved();
    await vi.advanceTimersByTimeAsync(10_000);
    expect(sent).toEqual([2]);
    expect(listeners.size).toBe(0);
  });
});
