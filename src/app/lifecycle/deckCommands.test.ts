import { afterEach, describe, expect, it, vi } from "vitest";
import { findTeam, findProject, hydrateDeck, paneBranch, serializeDeck, MAX_PANES, type Pane, type PaneIdle } from "../../domain/deck";
import type { Cmd } from "../../ipc/generated/lifecycle/Cmd";
import type { Outcome } from "../../ipc/generated/lifecycle/Outcome";
import type { SessionKey } from "../../ipc/generated/lifecycle/SessionKey";
import type { StartIdle } from "../../ipc/generated/lifecycle/StartIdle";
import type { WakeEdit } from "../../ipc/generated/lifecycle/WakeEdit";
import type { Admission } from "../../ipc/generated/roles/Admission";
import type { Judged } from "../../ipc/generated/roles/Judged";
import type { Reassignment } from "../../ipc/generated/roles/Reassignment";
import type { Seating } from "../../ipc/generated/roles/Seating";
import { log } from "../../ipc/log";
import { createDeckActions } from "../deckActions";
import { createDeckStore } from "../deckStore";
import { deckQueue } from "../deckWrites.test-support";
import { frameDoor } from "../stageFrames.test-support";
import { createDeckCommands } from "./deckCommands";
import { createStartFacts } from "./startFacts";
import { at, judged, rosterDoors } from "./rosterDoors.test-support";

const disposals: (() => void)[] = [];
afterEach(() => {
  for (const dispose of disposals.splice(0)) dispose();
  vi.restoreAllMocks();
});

/** Past every promise and timer queued so far. */
const flush = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

/** The real deck, the actions written past the owner's queue — a session
 * bound, a rename — the deck's one queue of writes over the real frames
 * through a test frame door, and the owner over them. The page's start
 * facts are made of the
 * deck, every agent in the catalog and no process; `asked.due` says whether
 * the machine still asks a command. */
function rig(toTray = false) {
  const store = createDeckStore();
  const roster = rosterDoors();
  const actions = createDeckActions(store);
  const door = frameDoor();
  const queue = deckQueue(store, door);
  disposals.push(queue.dispose);
  const facts = createStartFacts({
    deck: store,
    catalogReady: () => true,
    agents: () => new Map([["claude", { supportsResume: true }]]),
    contextReady: () => true,
    planInputs: () => null,
    sizeKey: () => "",
    planOf: () => null,
    slot: () => ({ kind: "none" }),
    opened: () => null,
    subscribe: store.subscribe,
  });
  const asked = { due: true };
  const planned = new Map<string, string>();
  const process = { failed: false, terminal: null as number | null | undefined };
  const confirmTeam = vi.fn<Parameters<typeof createDeckCommands>[3]["confirmTeam"]>();
  const owner = createDeckCommands(store, queue.writes, roster, {
    confirmTeam,
    confirmDetach: async (_id, _project, _folder, write) => write(() => true),
    assignments: {
      observe: () => process.terminal === undefined ? undefined : {
        terminal: process.terminal, activity: process.terminal === null ? null : "ready",
      },
      assign: async ({ project, pane, assignment }) => {
        const outcome = await carry({ kind: "assignSeat", project, pane, assignment });
        return outcome.kind === "rejected" ? "refused" : process.failed ? "failed" : "stopped";
      },
    },
    plannedRoleId: (pane) => planned.get(pane),
    suspendedToTray: () => toTray, facts, due: () => asked.due,
  });
  const carry = (cmd: Cmd): Promise<Outcome> => owner.carry({ id: { op: 1, index: 0 }, owner: "deck", cmd });
  const project = () => findProject(store.getSnapshot().projects, "ws-a");
  return { store, actions, roster, owner, carry, project, door, queue, facts, asked, planned, process, confirmTeam };
}

/** A project, its team holding `pane-1`, and the team open on the stage —
 * so a member seated on it moves its frame's key, and its write waits for
 * the frame. */
async function onStage(deck: ReturnType<typeof rig>) {
  await deck.carry(addProject);
  await deck.carry(team([member("pane-1", "lead")]));
  deck.store.dispatch({ type: "openTeam", projectId: "ws-a", teamId: "team-n" });
  await flush();
}

/** An answer held back until the test lets it go. */
function held<T>() {
  let give!: (value: T) => void;
  const promise = new Promise<T>((resolve) => {
    give = resolve;
  });
  return { promise, give };
}

const refusal = (why: "taken", address: string): Seating => ({ kind: "refused", refusal: { why: { kind: why }, address, open: [{ role: "impl", address: "impl-1" }] } });

const addProject: Cmd = { kind: "addProject", project: "ws-a", draft: { name: "app", worktreeBaseDir: null, folders: [{ id: "root", path: "/repo" }] } };
const member = (pane: string, role: string, extra: object = {}) => ({ pane, draft: { agentType: "claude", role, ...extra } });
const team = (members: ReturnType<typeof member>[], id = "team-n", n = 1): Cmd => ({
  kind: "addTeam",
  project: "ws-a",
  team: id,
  draft: { name: `api ${n}` },
  place: { kind: "attached", cwd: `/wt/kd-app-${n}`, branch: `kd/app/${n}` },
  members,
});
/** A standing team with nobody on it, for a member to move to. */
const rootTeam: Cmd = {
  kind: "addTeam", project: "ws-a", team: "team-root", draft: { name: "root" }, members: [],
  place: { kind: "attached", cwd: "/repo", branch: null, source: { folderId: "root" } },
};
const seat = (pane: string, role: string, extra: object = {}): Cmd => ({ kind: "addPane", project: "ws-a", team: "team-n", pane, draft: member(pane, role, extra).draft });

it("publishes the first folder and its team in one revision and checks both on replay", async () => {
  const { project, carry, store, confirmTeam } = rig();
  await carry({ kind: "addProject", project: "ws-a", draft: { name: "app", worktreeBaseDir: null, folders: [] } });
  const attach = { id: "notes", path: "/notes", identity: "1:2" };
  const destination = { cwd: attach.path, branch: null, source: { folderId: attach.id } };
  confirmTeam.mockImplementation(async (_id, _project, _folder, write) => write(() => true, destination));
  const place = { kind: "checking", instance: store.getSnapshot().projects[0].instance, folderId: attach.id, attach, replay: null } as const;
  const create: Cmd = { kind: "addTeam", project: "ws-a", team: "notes", draft: { name: "Notes" }, place, members: [] };
  const before = store.revision();
  expect((await carry({ ...create, draft: { name: " " } })).kind).toBe("rejected");
  expect(project()?.folders).toEqual([]);
  expect((await carry(create)).kind).toBe("seated");
  expect(project()?.folders).toEqual([attach]);
  expect(project()?.teams).toMatchObject([{ source: destination.source, location: { cwd: attach.path } }]);
  const replay = { ...place, replay: destination };
  expect((await carry({ ...create, place: replay })).kind).toBe("unchanged");
  expect((await carry({ ...create, place: { ...replay, attach: { ...attach, identity: "1:3" } } })).kind).toBe("rejected");
  expect(store.revision()).toBe(before + 1);
});

describe("assignment identity", () => {
  const first = "1b7ac324-a0a5-4bdd-8780-68dd358f8e3f";
  const second = "b58230e2-459b-4f4a-b8a0-c5e60738d451";
  const third = "88a787ab-c052-4a51-8a8a-33b98ba69b9c";

  it("fills missing assignments in one revision and publishes them without replacing a newer owner", async () => {
    const { carry, store, project, facts } = rig();
    await carry(addProject);
    const lead = { ...member("pane-1", "lead"), assignmentUuid: first };
    await carry(team([lead, member("pane-2", "impl-1"), member("pane-3", "impl-2")]));
    const cmd: Cmd = { kind: "identifyAssignments", assignments: { "pane-1": third, "pane-2": second, "pane-3": third } };
    const revision = store.revision() + 1;
    expect(await carry(cmd)).toEqual({ kind: "applied", revision });
    expect(project()?.panes.map((pane) => pane.team.assignmentUuid)).toEqual([first, second, third]);
    expect(facts.current().panes["pane-2"].assignmentUuid).toBe(second);
    expect(await carry(cmd)).toEqual({ kind: "unchanged", revision });
  });

  it("preserves identity on renumbering and changes it once on a move to another team", async () => {
    const { carry, project, owner } = rig();
    await carry(addProject);
    await carry(rootTeam);
    await carry(team([member("pane-1", "lead")]));
    await carry({ kind: "addPane", project: "ws-a", team: "team-n", pane: "pane-2", draft: member("pane-2", "impl-1").draft, assignmentUuid: first });
    expect(await owner.reassign("ws-a", "pane-1", "pane-2", "impl-2")).toMatchObject({ ok: true });
    expect(project()?.panes[1].team.assignmentUuid).toBe(first);
    const cmd: Cmd = { kind: "movePane", project: "ws-a", pane: "pane-2", to: "team-root", role: null, assignmentUuid: second };
    expect((await carry(cmd)).kind).toBe("applied");
    expect((await carry({ ...cmd, assignmentUuid: third })).kind).toBe("unchanged");
    expect(project()?.panes[1].team.assignmentUuid).toBe(second);
  });

  it("changes identity on a real role change and keeps it on replay or refusal", async () => {
    const { carry, project } = rig();
    await carry(addProject);
    const target = { ...member("pane-2", "impl-1"), assignmentUuid: first };
    await carry(team([member("pane-1", "lead"), target]));
    const cmd: Cmd = {
      kind: "assignSeat", project: "ws-a", pane: "pane-2", assignmentUuid: second,
      assignment: { caller: "pane-1", from: "impl-1", fromRoleId: null, role: "reviewer-1", terminal: 22, activity: "ready" },
    };
    expect((await carry(cmd)).kind).toBe("applied");
    expect((await carry(cmd)).kind).toBe("unchanged");
    expect((await carry({ ...cmd, assignmentUuid: third })).kind).toBe("rejected");
    expect(project()?.panes[1].team.assignmentUuid).toBe(second);
  });
});

describe("the deck's owner of lifecycle commands", () => {
  it("replays project edits only over their source or their exact result", async () => {
    const { carry, store, project } = rig();
    await carry(addProject);
    const expected = { name: "app", worktreeBaseDir: null, mark: null };
    const target = { ...expected, name: "new", mark: "N" };
    const replay: Cmd = { kind: "applyProjectEdit", project: "ws-a", instance: null, expected, target };
    expect(await carry(replay)).toEqual({ kind: "applied", revision: store.revision() });
    const revision = store.revision();
    expect(await carry(replay)).toEqual({ kind: "unchanged", revision });
    expect(await carry({ ...replay, instance: "old" })).toMatchObject({ kind: "rejected" });
    expect(await carry({ ...replay, target: { ...target, mark: null } })).toMatchObject({ kind: "rejected" });
    expect(store.revision()).toBe(revision);
    expect(project()).toMatchObject(target);
  });

  it("adds a project from its draft, answers the revision it landed at, and answers a repeat unchanged", async () => {
    const { store, carry, project } = rig();
    const folders = [{ id: "a", path: "/repo" }, { id: "b", path: "/notes", identity: "original" }];
    const draft = { name: "app", worktreeBaseDir: null, folders };
    const add: Cmd = { kind: "addProject", project: "ws-a", draft };
    expect(await carry(add)).toEqual({ kind: "applied", revision: store.revision() });
    const revision = store.revision();
    expect(project()?.folders).toEqual(folders);
    expect(await carry(add)).toEqual({ kind: "unchanged", revision });
    const replaced = [folders[0], { ...folders[1], identity: "replacement" }];
    expect(await carry({ ...add, draft: { ...draft, folders: replaced } })).toEqual({
      kind: "rejected", why: { kind: "failed" },
    });
    expect(store.revision()).toBe(revision);
    expect(project()?.folders).toEqual(folders);
  });

  it("changes project folders and recognizes replay after hydration without replacing older records", async () => {
    const { carry, project, actions, store } = rig();
    await carry(addProject);
    await carry(team([member("pane-1", "lead", { session: { id: "history" } })]));
    const before = store.getSnapshot();
    const root = { id: "root", path: "/repo" };
    const notes = { id: "notes", path: "/notes" };
    const add: Cmd = { kind: "addFolder", project: "ws-a", instance: before.projects[0].instance, expected: [root], folder: notes };
    expect(await carry(add)).toEqual({ kind: "applied", revision: store.revision() });
    expect(project()).toEqual({ ...before.projects[0], folders: [root, notes] });
    expect(store.getSnapshot().journal).toEqual(before.journal);

    const gitIdentity = { root: "/second", common: "/second/.git", identity: "git" };
    const second = { id: "second", path: "/second", identity: "dir", gitIdentity };
    const next: Cmd = { ...add, expected: [root, notes], folder: second };
    expect(await carry(next)).toEqual({ kind: "applied", revision: store.revision() });
    const extra = { ...second, future: true, gitIdentity: { identity: "git", extra: 1, common: "/second/.git", root: "/second" } };
    const stored = JSON.parse(serializeDeck(store.getSnapshot()));
    const restored = hydrateDeck(JSON.stringify({ ...stored, projects: [{ ...stored.projects[0], folders: [root, notes, extra] }] }));
    if (restored.kind !== "ok") throw new Error(restored.kind);
    actions.hydrate(restored.deck.state);
    const revision = store.revision();
    expect((await carry(next)).kind).toBe("rejected");
    const replay = { ...next, instance: null };
    expect(await carry(replay)).toEqual({ kind: "unchanged", revision });
    expect((await carry({ ...replay, expected: [notes, root] })).kind).toBe("rejected");
    expect((await carry({ ...replay, folder: { ...second, gitIdentity: { ...gitIdentity, identity: "new" } } })).kind).toBe("rejected");
    expect(store.revision()).toBe(revision);
    const last = { id: "last", path: "/last" };
    expect((await carry({ ...replay, expected: [root, notes, second], folder: last })).kind).toBe("applied");
    expect(JSON.parse(serializeDeck(store.getSnapshot())).projects[0]).toEqual({
      ...stored.projects[0], folders: [root, notes, extra, last],
    });

    const detach: Cmd = {
      kind: "detachFolder", project: "ws-a", instance: store.getSnapshot().projects[0].instance,
      folderId: "notes", expected: [root, notes, second, last],
    };
    expect((await carry({ ...detach, expected: [root, notes, last, second] })).kind).toBe("rejected");
    expect((await carry(detach)).kind).toBe("applied");
    const saved = store.revision();
    expect(await carry({ ...detach, instance: null })).toEqual({ kind: "unchanged", revision: saved });
    expect(JSON.parse(serializeDeck(store.getSnapshot())).projects[0]).toEqual({
      ...stored.projects[0], folders: [root, extra, last],
    });
    // Nothing ties this team to the folder it runs in.
    expect((await carry({
      kind: "addTeam", project: "ws-a", team: "team-b", draft: { name: "B" }, members: [],
      place: { kind: "attached", cwd: second.path, branch: null },
    })).kind).toBe("seated");
    const prior = JSON.parse(serializeDeck(store.getSnapshot())).projects[0];
    const first = { ...detach, folderId: root.id, expected: [root, second, last] };
    expect((await carry(first)).kind).toBe("applied");
    expect(JSON.parse(serializeDeck(store.getSnapshot())).projects[0]).toEqual({ ...prior, folders: [extra, last] });
    expect(await carry({ ...first, instance: null })).toEqual({ kind: "unchanged", revision: store.revision() });

    // B keeps its directory. Only C was put in this folder.
    expect((await carry({
      kind: "addTeam", project: "ws-a", team: "team-c", draft: { name: "C" }, members: [member("pane-2", "lead")],
      place: { kind: "attached", cwd: second.path, branch: null, source: { folderId: second.id } },
    })).kind).toBe("seated");
    const moved = {
      ...second, path: "/new", gitIdentity: { ...gitIdentity, root: "/new", common: "/new/.git" },
      sessionOrigins: [{ conversation: { agent: "cli", session: "s" }, cwd: second.path, otherFolderIds: [] }],
    };
    const change: Cmd = {
      kind: "changeFolder", project: "ws-a", instance: store.getSnapshot().projects[0].instance,
      folderId: second.id, expected: [second, last], target: [moved, last], movedTeams: ["team-c"],
    };
    expect((await carry(change)).kind).toBe("applied");
    const reload = hydrateDeck(serializeDeck(store.getSnapshot()));
    if (reload.kind !== "ok") throw new Error(reload.kind);
    actions.hydrate(reload.deck.state);
    expect(project()?.folders).toEqual([{ ...moved, future: true, gitIdentity: { ...moved.gitIdentity, extra: 1 } }, last]);
    expect(project()?.teams?.map((t) => t.location)).toMatchObject([{ cwd: "/wt/kd-app-1" }, { cwd: "/second" }, { cwd: "/new" }]);
    expect(project()?.panes.find((pane) => pane.id === "pane-2")?.start).toEqual({ kind: "fixed", cwd: "/second" });
    expect((await carry({ ...change, instance: null })).kind).toBe("unchanged");
    expect((await carry({ ...change, instance: null, target: [{ ...moved, sessionOrigins: [] }, last] })).kind).toBe("rejected");
    const legacy = { ...moved, sessionOrigins: [{ conversation: { agent: "cli", session: "s" }, cwd: second.path }] };
    expect((await carry({ ...change, instance: null, target: [legacy, last] })).kind).toBe("rejected");
    expect((await carry({ ...change, instance: null, movedTeams: ["team-b"] })).kind).toBe("rejected");

    const destination = { cwd: moved.path, branch: null, source: { folderId: second.id } } as const;
    const place = { kind: "checking", instance: "old", folderId: second.id, replay: destination } as const;
    const retarget: Cmd = {
      kind: "changeTeamTarget", project: "ws-a", team: "team-c", place,
      previous: { cwd: second.path, branch: null, generation: 1 },
    };
    const hydrated = store.revision();
    expect(await carry(retarget)).toEqual({ kind: "unchanged", revision: hydrated });
    const mismatch = { ...destination, source: { folderId: last.id } };
    expect((await carry({ ...retarget, place: { ...place, replay: mismatch } })).kind).toBe("rejected");
    expect(store.revision()).toBe(hydrated);

    // The same team goes on to a worktree made for it, once.
    const review = {
      cwd: "/wt/review", branch: "review",
      source: { folderId: last.id, registration: { checkout: "1:3", admin: "1:4" } },
    } as const;
    const move: Cmd = { kind: "moveTeam", project: "ws-a", team: "team-c", from: destination, to: review };
    expect((await carry({ ...move, from: mismatch })).kind).toBe("rejected");
    expect(store.revision()).toBe(hydrated);
    expect(await carry(move)).toEqual({ kind: "applied", revision: hydrated + 1 });
    expect(await carry(move)).toEqual({ kind: "unchanged", revision: hydrated + 1 });
    expect(project()?.teams?.find((row) => row.id === "team-c")).toMatchObject({ location: { cwd: review.cwd, branch: review.branch }, source: review.source });
    expect(project()?.panes.find((pane) => pane.id === "pane-2")?.start).toEqual({ kind: "fixed", cwd: "/second" });
    expect(store.lifecycleRoots().get("ws-a")?.teams["team-c"]).toMatchObject({ cwd: review.cwd, source: review.source });
  });

  it("suspends local agents and parks remote clients in one archive write, even on redelivery", async () => {
    const { store, carry, project } = rig();
    await carry(addProject);
    const client = member("pane-2", "impl-1", { location: { kind: "remote", endpoint: "ws://vps:4500" } });
    await carry(team([member("pane-1", "lead"), client]));
    const mark: Cmd = { kind: "markArchived", project: "ws-a", panes: ["pane-1"], park: ["pane-2"] };
    await carry(mark);
    expect(project()?.archived?.phase).toBe("archiving");
    expect(project()?.panes.map((pane) => [pane.id, pane.idle?.reason])).toEqual([
      ["pane-1", "suspended"],
      ["pane-2", "parked"],
    ]);
    const revision = store.revision();
    expect(await carry(mark)).toEqual({ kind: "unchanged", revision });
    // Put away owing its plantings, then — the next launch's retry done —
    // owing nothing.
    expect(await carry({ kind: "settleArchive", project: "ws-a", disarmOwed: true })).toEqual({ kind: "applied", revision: store.revision() });
    expect(project()?.archived).toMatchObject({ phase: "archived", warnings: { reaps: [], disarm: true } });
    expect(await carry({ kind: "settleArchive", project: "ws-a", disarmOwed: false })).toEqual({ kind: "applied", revision: store.revision() });
    expect(project()?.archived).toMatchObject({ phase: "archived" });
    expect(project()?.archived?.warnings).toBeUndefined();
    expect(await carry({ kind: "settleArchive", project: "ws-a", disarmOwed: false })).toEqual({ kind: "unchanged", revision: store.revision() });
    await carry({ kind: "clearArchived", project: "ws-a" });
    expect(project()?.archived).toBeUndefined();
  });

  it("asks the catalog for a new team's first members together, on a team holding nobody, and writes the addresses it gives", async () => {
    const { store, carry, roster, project } = rig();
    await carry(addProject);
    roster.admit.mockResolvedValueOnce(judged<Seating>({ kind: "seated", seats: [at("lead"), at("reviewer-1")] }));
    const reviewer = member("pane-2", "reviewer", { location: { kind: "remote", endpoint: "ws://vps:4500" } });
    expect(await carry(team([member("pane-1", "lead"), reviewer]))).toEqual({ kind: "seated", revision: store.revision(), panes: ["pane-1", "pane-2"], remote: ["pane-2"] });
    expect(roster.admit).toHaveBeenLastCalledWith([], ["lead", "reviewer"]);
    expect(project()?.panes.map((pane) => [pane.id, pane.team])).toEqual([
      ["pane-1", { teamId: "team-n", role: "lead", roleId: null }],
      ["pane-2", { teamId: "team-n", role: "reviewer-1", roleId: null }],
    ]);
    expect((await carry(team([member("pane-1", "lead")]))).kind).toBe("unchanged");
  });

  it("keeps each member's launch directory and branch when the team moves and the deck reopens", async () => {
    const { carry, store, actions, facts } = rig();
    await carry(addProject);
    await carry(team([member("pane-1", "lead")]));
    const before = store.getSnapshot();
    actions.hydrate({
      ...before,
      projects: before.projects.map((project) => ({
        ...project,
        teams: project.teams?.map((row) => ({ ...row, location: { kind: "attached", cwd: "/next", branch: "next" } })),
      })),
    });
    await carry(seat("pane-2", "impl-1"));
    const restored = hydrateDeck(serializeDeck(store.getSnapshot()));
    if (restored.kind !== "ok") throw new Error(restored.kind);
    actions.hydrate(restored.deck.state);
    const project = restored.deck.state.projects[0];
    const { panes } = facts.current();
    expect(project.panes.map((pane) => [panes[pane.id].cwd, paneBranch(project, pane)])).toEqual([
      ["/wt/kd-app-1", "kd/app/1"],
      ["/next", "next"],
    ]);
  });

  it("seats a member at the seat the catalog gives, the role it names beside the address included", async () => {
    const { carry, roster, project } = rig();
    await carry(addProject);
    roster.admit.mockResolvedValueOnce(judged<Seating>({ kind: "seated", seats: [{ address: "lead", roleId: "chief" }, at("impl-1")] }));
    expect((await carry(team([member("pane-1", "chief"), member("pane-2", "impl")]))).kind).toBe("seated");
    expect(project()?.panes.map((pane) => pane.team)).toEqual([
      { teamId: "team-n", role: "lead", roleId: "chief" },
      { teamId: "team-n", role: "impl-1", roleId: null },
    ]);
  });

  it("lands nothing of a team the catalog refuses — not even the team — and answers the refusal's code", async () => {
    const { carry, roster, project } = rig();
    await carry(addProject);
    roster.admit.mockResolvedValueOnce(judged(refusal("taken", "lead")));
    const refused = await carry(team([member("pane-3", "lead"), member("pane-4", "lead")], "team-m", 2));
    expect(refused).toEqual({ kind: "rejected", why: { kind: "role", why: "taken", role: "lead", open: ["impl-1"] } });
    const after = project();
    expect(after && findTeam(after, "team-m")).toBeUndefined();
    expect(after?.panes).toEqual([]);
  });

  it("draws a new team only once the catalog has answered", async () => {
    const { carry, roster, project } = rig();
    await carry(addProject);
    const answer = held<Judged<Seating>>();
    roster.admit.mockReturnValueOnce(answer.promise);
    const landing = carry(team([member("pane-1", "lead")]));
    await Promise.resolve();
    const before = project();
    expect(before && findTeam(before, "team-n")).toBeUndefined();
    answer.give(judged<Seating>({ kind: "seated", seats: [at("lead")] }));
    expect((await landing).kind).toBe("seated");
    const after = project();
    expect(after && findTeam(after, "team-n")).toBeDefined();
  });

  it("refuses a member that resumes a conversation another pane holds, writing nothing", async () => {
    const { carry, project } = rig();
    await carry(addProject);
    await carry(team([member("pane-1", "lead", { session: { id: "s-1" } })]));
    expect(await carry(seat("pane-2", "reviewer-1", { session: { id: "s-1" } }))).toEqual({ kind: "rejected", why: { kind: "sessionHeld" } });
    expect(project()?.panes.map((pane) => pane.id)).toEqual(["pane-1"]);
  });

  it("refuses two first members resuming one conversation, writing nothing", async () => {
    const { carry, project } = rig();
    await carry(addProject);
    const both = await carry(team([member("pane-1", "lead", { session: { id: "s-1" } }), member("pane-2", "reviewer-1", { session: { id: "s-1" } })]));
    expect(both).toEqual({ kind: "rejected", why: { kind: "sessionHeld" } });
    const after = project();
    expect(after && findTeam(after, "team-n")).toBeUndefined();
    expect(after?.panes).toEqual([]);
  });

  it("checks a continuation's planned role against the actual seat before writing it", async () => {
    const deck = rig();
    await onStage(deck);
    deck.planned.set("pane-2", "reviewer");
    const landing = seat("pane-2", "impl-1", { session: { id: "s-1" } });
    expect(await deck.carry(landing)).toEqual({ kind: "rejected", why: { kind: "notTaken", what: "agent" } });
    expect(deck.project()?.panes.map((pane) => pane.id)).toEqual(["pane-1"]);
    deck.planned.set("pane-2", "impl");
    expect((await deck.carry(landing)).kind).toBe("seated");
  });

  it("asks the claim rule after the catalog answered, against conversations as they are then", async () => {
    const { carry, roster, actions, project } = rig();
    await carry(addProject);
    await carry(team([member("pane-1", "lead")]));
    const answer = held<Judged<Seating>>();
    roster.admit.mockReturnValueOnce(answer.promise);
    const landing = carry(seat("pane-2", "reviewer-1", { session: { id: "s-1" } }));
    // While the catalog is asked, another pane binds the conversation — a
    // writer of sessions that is not the owner's queue.
    await Promise.resolve();
    actions.setPaneSession("ws-a", "pane-1", { id: "s-1", boundAt: "now" });
    answer.give(judged<Seating>({ kind: "seated", seats: [at("reviewer-1")] }));
    expect(await landing).toEqual({ kind: "rejected", why: { kind: "sessionHeld" } });
    expect(project()?.panes.map((pane) => pane.id)).toEqual(["pane-1"]);
  });

  it("judges the claim on the deck it writes: a conversation bound while the seat waited for its frame is held, and nothing lands", async () => {
    // The claim guards the seat's write: were it judged before the wait for
    // the frame, a binding landing in that wait would leave two panes
    // holding one conversation.
    const deck = rig();
    await onStage(deck);
    deck.door.hold();
    const asked = deck.door.calls.length;
    const landing = deck.carry(seat("pane-2", "reviewer-1", { session: { id: "s-1" } }));
    await flush();
    expect(deck.door.calls).toHaveLength(asked + 1);
    // While the seat waits, another pane binds the conversation — a writer
    // of sessions that is not the deck's queue.
    deck.actions.setPaneSession("ws-a", "pane-1", { id: "s-1", boundAt: "now" });
    deck.door.release();
    expect(await landing).toEqual({ kind: "rejected", why: { kind: "sessionHeld" } });
    expect(deck.project()?.panes.map((pane) => pane.id)).toEqual(["pane-1"]);
  });

  it("refuses a command as failed when the frame of the deck it writes does not come, writes nothing, and goes on", async () => {
    const warn = vi.spyOn(log, "warn");
    const deck = rig();
    await onStage(deck);
    const before = deck.store.getSnapshot();
    deck.door.fail({ kind: "refused", why: { kind: "noChrome" } });
    expect(await deck.carry(seat("pane-2", "impl-1"))).toEqual({ kind: "rejected", why: { kind: "failed" } });
    expect(deck.store.getSnapshot()).toBe(before);
    expect(warn).toHaveBeenCalledWith("web:stage", expect.stringContaining('"noChrome"'));
    expect((await deck.carry(seat("pane-2", "impl-1"))).kind).toBe("seated");
  });

  it("answers the revision its write landed at, not one a write past the queue moved the deck to after it", async () => {
    const deck = rig();
    await deck.carry(addProject);
    let landed: number | null = null;
    deck.store.subscribe(() => {
      if (landed !== null || !deck.project()?.panes.some((pane) => pane.id === "pane-1")) return;
      landed = deck.store.revision();
      // A rename right after the write, before its answer is read.
      queueMicrotask(() => deck.actions.renameTeam("ws-a", "team-n", "platform"));
    });
    expect(await deck.carry(team([member("pane-1", "lead")]))).toEqual({ kind: "seated", revision: landed, panes: ["pane-1"], remote: [] });
    expect(deck.store.revision()).toBe((landed ?? 0) + 1);
    // A write that changes nothing: unchanged, at the revision it was planned on.
    expect(await deck.carry({ kind: "retryTeam", project: "ws-a", team: "team-n" })).toEqual({ kind: "unchanged", revision: deck.store.revision() });
  });

  it("seats the first members a team asked again is missing, asked against what it holds, and answers unchanged only when none is", async () => {
    const { store, carry, roster, project } = rig();
    await carry(addProject);
    // A deck that kept the team with only part of its first members.
    await carry(team([member("pane-1", "lead")]));
    const whole = team([member("pane-1", "lead"), member("pane-2", "reviewer-1")]);
    expect(await carry(whole)).toEqual({ kind: "seated", revision: store.revision(), panes: ["pane-2"], remote: [] });
    expect(roster.admit).toHaveBeenLastCalledWith([at("lead")], ["reviewer-1"]);
    expect(project()?.panes.map((pane) => [pane.id, pane.team.teamId])).toEqual([
      ["pane-1", "team-n"],
      ["pane-2", "team-n"],
    ]);
    expect((await carry(whole)).kind).toBe("unchanged");
  });

  it("seats a pane under the catalog's address for the team as it holds, refuses one it refuses, and answers a repeat unchanged", async () => {
    const { store, carry, roster, project } = rig();
    await carry(addProject);
    await carry(team([member("pane-1", "lead")]));
    roster.admit.mockResolvedValueOnce(judged<Seating>({ kind: "seated", seats: [at("reviewer-1")] }));
    const reviewer = seat("pane-2", "reviewer", { location: { kind: "remote", endpoint: "ws://vps:4500" } });
    expect(await carry(reviewer)).toEqual({ kind: "seated", revision: store.revision(), panes: ["pane-2"], remote: ["pane-2"] });
    expect(roster.admit).toHaveBeenLastCalledWith([at("lead")], ["reviewer"]);
    expect(project()?.panes.find((pane) => pane.id === "pane-2")?.team.role).toBe("reviewer-1");
    expect((await carry(reviewer)).kind).toBe("unchanged");
    roster.admit.mockResolvedValueOnce(judged(refusal("taken", "lead")));
    expect((await carry(seat("pane-3", "lead"))).kind).toBe("rejected");
    expect(project()?.panes.map((pane) => pane.id)).toEqual(["pane-1", "pane-2"]);
  });

  it("moves a member to a standing team, its role carried as onto a team holding nobody, and to no other", async () => {
    const { carry, roster, project } = rig();
    await carry(addProject);
    await carry(team([member("pane-1", "lead", { session: { id: "s-1" } }), member("pane-2", "reviewer-1")]));
    expect((await carry({ kind: "movePane", project: "ws-a", pane: "pane-1", to: "team-root", role: null })).kind).toBe("rejected");
    await carry(rootTeam);
    expect((await carry({ kind: "movePane", project: "ws-a", pane: "pane-1", to: "team-root", role: null })).kind).toBe("applied");
    expect(roster.carry).toHaveBeenLastCalledWith([], at("lead"));
    const moved = project()?.panes.find((pane) => pane.id === "pane-1");
    expect(moved?.team).toEqual({ teamId: "team-root", role: "lead", roleId: null });
    expect(moved?.session).toBeUndefined();
    expect((await carry({ kind: "movePane", project: "ws-a", pane: "pane-1", to: "team-root", role: null })).kind).toBe("unchanged");
  });

  it("moves a member under the role the person picked, the team's roster asked without it, and refuses one the catalog refuses", async () => {
    const { carry, roster, project } = rig();
    await carry(addProject);
    await carry(rootTeam);
    await carry(team([member("pane-1", "lead"), member("pane-2", "reviewer-1")]));
    expect((await carry({ kind: "movePane", project: "ws-a", pane: "pane-2", to: "team-root", role: "lead" })).kind).toBe("applied");
    expect(roster.admit).toHaveBeenLastCalledWith([], ["lead"]);
    expect(project()?.panes.find((pane) => pane.id === "pane-2")?.team).toEqual({ teamId: "team-root", role: "lead", roleId: null });
    roster.admit.mockResolvedValueOnce(judged(refusal("taken", "lead")));
    const refused = await carry({ kind: "movePane", project: "ws-a", pane: "pane-1", to: "team-root", role: "lead" });
    expect(roster.admit).toHaveBeenLastCalledWith([at("lead")], ["lead"]);
    expect(refused).toEqual({ kind: "rejected", why: { kind: "role", why: "taken", role: "lead", open: ["impl-1"] } });
    expect(project()?.panes.find((pane) => pane.id === "pane-1")?.team.teamId).toBe("team-n");
  });

  it("carries a moved member's whole seat, and writes the one the catalog gives", async () => {
    const { carry, roster, project } = rig();
    await carry(addProject);
    await carry(rootTeam);
    roster.admit.mockResolvedValueOnce(judged<Seating>({ kind: "seated", seats: [{ address: "lead", roleId: "chief" }] }));
    await carry(team([member("pane-1", "chief")]));
    expect((await carry({ kind: "movePane", project: "ws-a", pane: "pane-1", to: "team-root", role: null })).kind).toBe("applied");
    expect(roster.carry).toHaveBeenLastCalledWith([], { address: "lead", roleId: "chief" });
    expect(project()?.panes[0].team).toEqual({ teamId: "team-root", role: "lead", roleId: "chief" });
  });

  it("leaves a member on its team when the catalog refuses the move", async () => {
    const { carry, roster, project } = rig();
    await carry(addProject);
    await carry(rootTeam);
    await carry(team([member("pane-1", "lead"), member("pane-2", "impl-1")]));
    const leaderless = { kind: "misfit" as const, problem: { kind: "leaderless" as const } };
    roster.carry.mockResolvedValueOnce(judged<Admission>({ kind: "refused", refusal: { why: leaderless, address: "impl-1", open: [] } }));
    expect(await carry({ kind: "movePane", project: "ws-a", pane: "pane-2", to: "team-root", role: null })).toEqual({
      kind: "rejected",
      why: { kind: "role", why: "misfit", role: "impl-1", open: [], problem: { kind: "leaderless" } },
    });
    expect(project()?.panes[1].team).toMatchObject({ teamId: "team-n", role: "impl-1" });
  });

  it("removes a pane, a team with its members, and a project — a repeat finds them gone", async () => {
    const { store, carry, project } = rig();
    await carry(addProject);
    await carry(team([member("pane-1", "lead"), member("pane-2", "reviewer-1")]));
    expect((await carry({ kind: "removePane", project: "ws-a", pane: "pane-2" })).kind).toBe("applied");
    expect((await carry({ kind: "removePane", project: "ws-a", pane: "pane-2" })).kind).toBe("unchanged");
    expect((await carry({ kind: "removeTeam", project: "ws-a", team: "team-n" })).kind).toBe("applied");
    const left = project();
    expect(left?.panes).toEqual([]);
    expect(left && findTeam(left, "team-n")).toBeUndefined();
    expect((await carry({ kind: "removeTeam", project: "ws-a", team: "team-n" })).kind).toBe("unchanged");
    expect((await carry({ kind: "removeProject", project: "ws-a" })).kind).toBe("applied");
    expect(store.getSnapshot().projects).toEqual([]);
  });

  it("settles, fails and retries a team whose worktree is being made", async () => {
    const { carry, project } = rig();
    const repo = { id: "k0", path: "/src/k0" };
    await carry({ ...addProject, draft: { ...addProject.draft, folders: [...addProject.draft.folders, repo] } });
    await carry({
      kind: "addTeam",
      project: "ws-a",
      team: "team-n",
      draft: { name: "api" },
      place: { kind: "provisioning", op: 4, repo: repo.path, path: "/wt/kd-app-1", branch: "kd/app/1", base: null },
      members: [member("pane-1", "lead")],
    });
    const team = () => {
      const current = project();
      return current ? findTeam(current, "team-n") : undefined;
    };
    const location = () => team()?.location;
    expect(project()?.panes[0].start).toEqual({ kind: "pending" });
    expect(location()).toMatchObject({ kind: "provisioning", intent: { repo: "/src/k0", path: "/wt/kd-app-1", branch: "kd/app/1" } });
    await carry({ kind: "failTeam", project: "ws-a", team: "team-n", reason: "no space" });
    expect(location()).toMatchObject({ error: "no space" });
    await carry({ kind: "retryTeam", project: "ws-a", team: "team-n" });
    expect(location()).not.toHaveProperty("error");
    const source = { folderId: repo.id, registration: { checkout: "1:3", admin: "1:4" } };
    await carry({ kind: "settleTeam", project: "ws-a", team: "team-n", cwd: "/wt/kd-app-1", branch: "kd/app/1", source });
    expect(team()?.source).toEqual(source);
    expect(project()?.panes[0].start).toEqual({ kind: "fixed", cwd: "/wt/kd-app-1", branch: "kd/app/1" });
    expect(location()).toEqual({ kind: "attached", cwd: "/wt/kd-app-1", branch: "kd/app/1" });
  });

  it("refuses a command that is not the deck's", async () => {
    const { carry } = rig();
    expect(await carry({ kind: "forgetBoards", project: "ws-a" })).toEqual({
      kind: "rejected",
      why: { kind: "wrongOwner", command: "forgetBoards" },
    });
  });

  it("refuses a seat, or first members, past a team's cap — as the team's own kind, before the catalog is asked", async () => {
    const { carry, roster, project } = rig();
    await carry(addProject);
    const crowd = Array.from({ length: MAX_PANES + 1 }, (_, i) => member(`pane-${i + 1}`, i === 0 ? "lead" : `impl-${i}`));
    expect(await carry(team(crowd))).toEqual({ kind: "rejected", why: { kind: "teamFull" } });
    await carry(team(crowd.slice(0, MAX_PANES)));
    roster.admit.mockClear();
    expect(await carry(seat("pane-99", "reviewer-1"))).toEqual({ kind: "rejected", why: { kind: "teamFull" } });
    expect(roster.admit).not.toHaveBeenCalled();
    expect(project()?.panes).toHaveLength(MAX_PANES);
  });

  it("only acknowledges a repeated suspension when the marker is actually present", async () => {
    const { carry, store } = rig(true);
    await carry(addProject);
    await carry(team([member("pane-1", "lead"), member("pane-2", "impl-1", { location: { kind: "remote", endpoint: "ws://vps:4500" } })]));
    const suspend = (pane: string) => carry({ kind: "markSuspended", project: "ws-a", pane });
    const before = store.revision();
    for (const pane of ["pane-2", "pane-3"]) {
      expect(await suspend(pane)).toEqual({ kind: "rejected", why: { kind: "notTaken", what: "agent" } });
    }
    expect(store.revision()).toBe(before);
    expect((await suspend("pane-1")).kind).toBe("applied");
    expect(await suspend("pane-1")).toEqual({ kind: "unchanged", revision: store.revision() });
  });

  it("marks a suspended pane, and shelves it in the tray only when that is the person's placement — never one put back after a failed wake", async () => {
    for (const [toTray, putBack] of [[false, false], [true, false], [true, true]] as const) {
      const { store, carry } = rig(toTray);
      await carry(addProject);
      await carry(team([member("pane-1", "lead")]));
      expect((await carry({ kind: "markSuspended", project: "ws-a", pane: "pane-1", ...(putBack && { putBack }) })).kind).toBe("applied");
      const state = store.getSnapshot();
      expect(state.projects[0].panes[0].idle).toMatchObject({ reason: "suspended" });
      expect(state.viewByProject["ws-a"]?.suspendedTray ?? []).toEqual(toTray && !putBack ? ["pane-1"] : []);
    }
  });
});

/** Who asked for a member, as its door writes it in the member's draft. */
const PERSON = { landing: { asker: "user" } };
const AGENT = { landing: { asker: "agent" } };
/** Another project, ws-b: on screen once added. */
const elsewhere: Cmd = { kind: "addProject", project: "ws-b", draft: { name: "site", worktreeBaseDir: null, folders: [{ id: "root", path: "/site" }] } };

/**
 * ws-a, its team holding pane-1 and pane-2 open on the stage, pane-1
 * selected — and maximized, unless `maximized` is false — then ws-b on
 * screen in front of it. Every step written through the deck's queue, so
 * each frame is in before its deck.
 */
async function teamBehind(deck: ReturnType<typeof rig>, maximized = true) {
  await deck.carry(addProject);
  await deck.carry(team([member("pane-1", "lead"), member("pane-2", "impl-1")]));
  await deck.queue.writes.write((draft) => {
    draft.openTeam("ws-a", "team-n");
    if (maximized) draft.toggleFocus("ws-a", "pane-1");
  });
  await deck.carry(elsewhere);
}

/** What the person sees: the project on screen, and each one's view. */
const viewOf = (deck: ReturnType<typeof rig>) => {
  const { activeId, viewByProject } = deck.store.getSnapshot();
  return { activeId, viewByProject };
};

describe("a member's landing, in the step that seats it", () => {
  it("shows a member the person asked for in the write that seats it, the frame of that view prepared before the deck is written", async () => {
    const deck = rig();
    await teamBehind(deck);
    expect(viewOf(deck)).toEqual({ activeId: "ws-b", viewByProject: { "ws-a": { teamOpen: "team-n", select: "pane-1", focus: ["pane-1"] } } });
    deck.door.hold();
    const asked = deck.door.calls.length;
    const seating = deck.carry(seat("pane-3", "impl-2", PERSON));
    await flush();
    // The frame asked is the one of the view the person will see — the
    // newcomer in the maximize — so its first size is the stage's; and the
    // deck does not hold it yet.
    expect(deck.door.calls).toHaveLength(asked + 1);
    const ask = deck.door.calls[deck.door.calls.length - 1]?.find((one) => one.team === "team-n");
    expect(ask?.members).toEqual(["pane-1", "pane-2", "pane-3"]);
    expect(ask?.view.maximized).toBe("pane-3");
    expect(deck.project()?.panes.map((pane) => pane.id)).toEqual(["pane-1", "pane-2"]);
    deck.door.release();
    expect((await seating).kind).toBe("seated");
    expect(viewOf(deck)).toEqual({ activeId: "ws-a", viewByProject: { "ws-a": { teamOpen: "team-n", select: "pane-3", focus: ["pane-3"] } } });
    expect(deck.queue.unframed).toEqual([]);
  });

  it("changes nothing of the view for a member an agent asked for, or one whose draft was written before landings were", async () => {
    for (const [who, extra] of [
      ["an agent", AGENT],
      ["an old draft", {}],
    ] as const) {
      const deck = rig();
      await teamBehind(deck);
      const before = viewOf(deck);
      expect((await deck.carry(seat("pane-3", "impl-2", extra))).kind, who).toBe("seated");
      expect(deck.project()?.panes.map((pane) => pane.id), who).toEqual(["pane-1", "pane-2", "pane-3"]);
      expect(viewOf(deck), who).toEqual(before);
    }
  });

  it("writes no landing on the pane: it is the view's, not the row's", async () => {
    const deck = rig();
    await teamBehind(deck);
    await deck.carry(seat("pane-3", "impl-2", PERSON));
    expect(deck.project()?.panes.find((pane) => pane.id === "pane-3")).not.toHaveProperty("landing");
  });

  it("lands nothing when the frame of the deck it writes does not come: no member, the view as it was", async () => {
    vi.spyOn(log, "warn");
    const deck = rig();
    await teamBehind(deck);
    const before = deck.store.getSnapshot();
    deck.door.fail({ kind: "refused", why: { kind: "noChrome" } });
    expect(await deck.carry(seat("pane-3", "impl-2", PERSON))).toEqual({ kind: "rejected", why: { kind: "failed" } });
    expect(deck.store.getSnapshot()).toBe(before);
  });

  it("leaves the view alone when the member is asked again and is there", async () => {
    const deck = rig();
    await teamBehind(deck);
    await deck.carry(seat("pane-3", "impl-2", PERSON));
    deck.actions.selectPane("ws-a", "pane-1");
    deck.actions.selectProject("ws-b");
    const before = viewOf(deck);
    expect((await deck.carry(seat("pane-3", "impl-2", PERSON))).kind).toBe("unchanged");
    expect(viewOf(deck)).toEqual(before);
  });

  it("takes off a maximize the stage did not show on the grid a member is seated on, whoever asked: the person's stands in its place", async () => {
    for (const [who, extra] of [
      ["an agent", AGENT],
      ["the person", PERSON],
    ] as const) {
      const deck = rig();
      await teamBehind(deck);
      // pane-2 minimized: the grid shows pane-1 alone, its maximize masked.
      await deck.queue.writes.write((draft) => draft.toggleMinimize("ws-a", "pane-2"));
      expect(viewOf(deck), who).toEqual({ activeId: "ws-b", viewByProject: { "ws-a": { teamOpen: "team-n", select: "pane-1", focus: ["pane-1"], minimized: ["pane-2"] } } });
      expect((await deck.carry(seat("pane-3", "impl-2", extra))).kind, who).toBe("seated");
      expect(viewOf(deck), who).toEqual(
        extra === PERSON
          ? { activeId: "ws-a", viewByProject: { "ws-a": { teamOpen: "team-n", select: "pane-3", minimized: ["pane-2"] } } }
          : { activeId: "ws-b", viewByProject: { "ws-a": { teamOpen: "team-n", select: "pane-1", minimized: ["pane-2"] } } },
      );
    }
  });

  it("shows the first of a new team's first members the person asked for", async () => {
    const deck = rig();
    await deck.carry(addProject);
    await deck.carry(elsewhere);
    const members = [member("pane-1", "lead", AGENT), member("pane-2", "impl-1", PERSON), member("pane-3", "impl-2", PERSON)];
    expect((await deck.carry(team(members))).kind).toBe("seated");
    expect(viewOf(deck)).toEqual({ activeId: "ws-a", viewByProject: { "ws-a": { teamOpen: "team-n", select: "pane-2" } } });
  });

  it("lands nothing of first members the deck takes back, and takes back none of the panes it held", async () => {
    const deck = rig();
    await teamBehind(deck, false);
    const before = viewOf(deck);
    const held = deck.project()?.panes;
    // The one way the deck does not take a member: a pane id the project
    // already holds, on another team.
    const refused = await deck.carry(team([member("pane-7", "lead", PERSON), member("pane-2", "impl-1", PERSON)], "team-m", 2));
    expect(refused).toEqual({ kind: "rejected", why: { kind: "notTaken", what: "agent" } });
    const after = deck.project();
    expect(after && findTeam(after, "team-m")).toBeUndefined();
    expect(after?.panes).toEqual(held);
    expect(viewOf(deck)).toEqual(before);
  });
});

describe("the members a step seated, answered once its write landed", () => {
  it("names a new team's first members, a seated pane, and the ones a team asked again was missing — none a repeat finds there", async () => {
    const deck = rig();
    await deck.carry(addProject);
    expect(await deck.carry(team([member("pane-1", "lead"), member("pane-2", "impl-1")]))).toMatchObject({ kind: "seated", panes: ["pane-1", "pane-2"] });
    expect(await deck.carry(seat("pane-3", "impl-2"))).toMatchObject({ kind: "seated", panes: ["pane-3"] });
    expect((await deck.carry(seat("pane-3", "impl-2"))).kind).toBe("unchanged");
    // A deck that kept a team with only part of its first members.
    expect(await deck.carry(team([member("pane-4", "lead")], "team-m", 2))).toMatchObject({ kind: "seated", panes: ["pane-4"] });
    expect(await deck.carry(team([member("pane-4", "lead"), member("pane-5", "impl-1")], "team-m", 2))).toMatchObject({ kind: "seated", panes: ["pane-5"] });
    expect((await deck.carry(team([member("pane-4", "lead"), member("pane-5", "impl-1")], "team-m", 2))).kind).toBe("unchanged");
  });

  it("answers only once the write is in: not while its frame is asked", async () => {
    const deck = rig();
    await onStage(deck);
    deck.door.hold();
    let answered = false;
    const seating = deck.carry(seat("pane-2", "impl-1")).finally(() => (answered = true));
    await flush();
    expect(answered).toBe(false);
    deck.door.release();
    expect(await seating).toMatchObject({ kind: "seated", panes: ["pane-2"] });
  });

  it("tells none of a step the catalog refuses, the frames fail, or the deck takes back", async () => {
    vi.spyOn(log, "warn");
    const deck = rig();
    await onStage(deck);
    const held = deck.project()?.panes;
    deck.roster.admit.mockResolvedValueOnce(judged(refusal("taken", "lead")));
    expect((await deck.carry(seat("pane-2", "lead"))).kind).toBe("rejected");
    deck.roster.admit.mockResolvedValueOnce(judged(refusal("taken", "lead")));
    expect((await deck.carry(team([member("pane-3", "lead")], "team-m", 2))).kind).toBe("rejected");
    deck.door.fail({ kind: "refused", why: { kind: "noChrome" } });
    expect(await deck.carry(seat("pane-2", "impl-1"))).toEqual({ kind: "rejected", why: { kind: "failed" } });
    // The one way the deck does not take a member: a pane id the project
    // already holds, on another team.
    expect(await deck.carry(team([member("pane-7", "lead"), member("pane-1", "impl-1")], "team-m", 2))).toEqual({
      kind: "rejected",
      why: { kind: "notTaken", what: "agent" },
    });
    expect(deck.project()?.panes).toEqual(held);
  });
});

/** A fork the person asked for, right after pane-1. */
const FORK = { landing: { asker: "user", after: "pane-1" } };

describe("a fork's arrival, in the step that seats it", () => {
  it("is declared for a member whose landing names the member it stands after: the arrangement is told before the frames are asked and the deck written", async () => {
    const deck = rig();
    await onStage(deck);
    const asked = deck.door.calls.length;
    deck.queue.arrivals.hold();
    const seating = deck.carry(seat("pane-2", "impl-1", FORK));
    await flush();
    expect(deck.queue.arrivals.told).toEqual([{ team: "team-n", pane: "pane-2", after: "pane-1" }]);
    expect(deck.door.calls).toHaveLength(asked);
    expect(deck.project()?.panes.map((pane) => pane.id)).toEqual(["pane-1"]);

    deck.queue.arrivals.release();
    expect((await seating).kind).toBe("seated");
    expect(deck.door.calls).toHaveLength(asked + 1);
    expect(deck.project()?.panes.map((pane) => pane.id)).toEqual(["pane-1", "pane-2"]);
  });

  it("is declared for none whose landing names no member, nor one whose draft was written before landings were", async () => {
    const deck = rig();
    await onStage(deck);
    expect((await deck.carry(seat("pane-2", "impl-1", PERSON))).kind).toBe("seated");
    expect((await deck.carry(seat("pane-3", "impl-2"))).kind).toBe("seated");
    expect(deck.queue.arrivals.told).toEqual([]);
  });

  it("is declared for none the catalog refuses, the deck takes back, or a repeat finds there", async () => {
    const deck = rig();
    await onStage(deck);
    deck.roster.admit.mockResolvedValueOnce(judged(refusal("taken", "lead")));
    expect((await deck.carry(seat("pane-2", "lead", FORK))).kind).toBe("rejected");
    // The one way the deck does not take a member: a pane id the project
    // already holds, on another team.
    expect(await deck.carry(team([member("pane-7", "lead", FORK), member("pane-1", "impl-1")], "team-m", 2))).toEqual({
      kind: "rejected",
      why: { kind: "notTaken", what: "agent" },
    });
    expect(deck.queue.arrivals.told).toEqual([]);
    expect((await deck.carry(seat("pane-2", "impl-1", FORK))).kind).toBe("seated");
    expect((await deck.carry(seat("pane-2", "impl-1", FORK))).kind).toBe("unchanged");
    expect(deck.queue.arrivals.told).toEqual([{ team: "team-n", pane: "pane-2", after: "pane-1" }]);
  });

  it("refuses the member as failed when its arrival gets no answer: nothing written, nobody told as seated", async () => {
    vi.spyOn(log, "warn");
    const deck = rig();
    await onStage(deck);
    const before = deck.store.getSnapshot();
    deck.queue.arrivals.answer({ kind: "fault", fault: { kind: "unreachable" } });
    expect(await deck.carry(seat("pane-2", "impl-1", FORK))).toEqual({ kind: "rejected", why: { kind: "failed" } });
    expect(deck.store.getSnapshot()).toBe(before);
  });
});

describe("the owner's one queue", () => {
  it("runs a step only once the one before it is done, the catalog's answer included", async () => {
    const { carry, roster, project } = rig();
    await carry(addProject);
    await carry(team([member("pane-1", "lead")]));
    const first = held<Judged<Seating>>();
    roster.admit.mockReturnValueOnce(first.promise);
    const seating = carry(seat("pane-2", "impl-1"));
    const removing = carry({ kind: "removeTeam", project: "ws-a", team: "team-n" });
    await Promise.resolve();
    expect(project()?.panes.map((pane) => pane.id)).toEqual(["pane-1"]);
    const current = project();
    expect(current && findTeam(current, "team-n")).toBeDefined();
    first.give(judged<Seating>({ kind: "seated", seats: [at("impl-1")] }));
    expect((await seating).kind).toBe("seated");
    expect((await removing).kind).toBe("applied");
    expect(project()?.panes).toEqual([]);
  });

  it("goes on past a step that failed: the failure answers its own caller", async () => {
    const { carry, roster } = rig();
    await carry(addProject);
    await carry(team([member("pane-1", "lead")]));
    roster.admit.mockRejectedValueOnce(new Error("the door broke"));
    await expect(carry(seat("pane-2", "impl-1"))).rejects.toThrow("the door broke");
    expect((await carry(seat("pane-3", "impl-1"))).kind).toBe("seated");
  });

  it("writes nothing for a step still asking when the runtime goes, and runs none after", async () => {
    const { carry, roster, owner, project } = rig();
    await carry(addProject);
    await carry(team([member("pane-1", "lead")]));
    const answer = held<Judged<Seating>>();
    roster.admit.mockReturnValueOnce(answer.promise);
    const seating = carry(seat("pane-2", "impl-1"));
    await Promise.resolve();
    owner.dispose();
    answer.give(judged<Seating>({ kind: "seated", seats: [at("impl-1")] }));
    await expect(seating).rejects.toThrow("gone");
    await expect(carry({ kind: "removeTeam", project: "ws-a", team: "team-n" })).rejects.toThrow("gone");
    expect(project()?.panes.map((pane) => pane.id)).toEqual(["pane-1"]);
  });

  it("ends a step as gone when the deck's queue goes while its write waits for the frame", async () => {
    const deck = rig();
    await onStage(deck);
    deck.door.hold();
    const seating = deck.carry(seat("pane-2", "impl-1"));
    await flush();
    deck.queue.writes.dispose();
    await expect(seating).rejects.toThrow("gone");
    expect(deck.project()?.panes.map((pane) => pane.id)).toEqual(["pane-1"]);
  });

  it("writes nothing for a move or a new role still asking when the runtime goes", async () => {
    for (const asks of ["move", "reassign"] as const) {
      const { carry, roster, owner, project } = rig();
      await carry(addProject);
      await carry(rootTeam);
      await carry(team([member("pane-1", "lead"), member("pane-2", "impl-1")]));
      const before = project();
      const moved = held<Judged<Admission>>();
      const reseated = held<Judged<Reassignment>>();
      roster.carry.mockReturnValueOnce(moved.promise);
      roster.reassign.mockReturnValueOnce(reseated.promise);
      const step =
        asks === "move"
          ? carry({ kind: "movePane", project: "ws-a", pane: "pane-2", to: "team-root", role: null })
          : owner.reassign("ws-a", "pane-1", "pane-2", "reviewer-1");
      await Promise.resolve();
      owner.dispose();
      moved.give(judged<Admission>({ kind: "admitted", seat: at("impl-1") }));
      reseated.give(judged<Reassignment>({ kind: "admitted", seat: at("reviewer-1") }));
      await expect(step).rejects.toThrow("gone");
      expect(project(), asks).toEqual(before);
    }
  });
});

describe("a member's new role, asked by an agent", () => {
  const ok = (role: string) => ({ ok: true, launch: "stopped", role, roleId: null, team: { id: "team-n", name: "api 1" } });

  it("keeps the conversation when only the number changes and refuses a busy change of role", async () => {
    const { carry, actions, owner, project, process } = rig();
    await carry(addProject);
    await carry(team([member("pane-1", "lead"), member("pane-2", "impl-1")]));
    actions.setPaneSession("ws-a", "pane-2", { id: "original", boundAt: "now" });
    process.terminal = undefined;
    expect(await owner.reassign("ws-a", "pane-1", "pane-2", "impl-2")).toMatchObject({ ok: true, role: "impl-2" });
    expect(await owner.reassign("ws-a", "pane-1", "pane-2", "reviewer-1")).toEqual({ ok: false, refusal: { kind: "busy" } });
    expect(project()?.panes[1].session?.id).toBe("original");
  });

  it("reports the saved seat and a failed replacement as a partial failure", async () => {
    const { carry, owner, project, process } = rig();
    await carry(addProject);
    await carry(team([member("pane-1", "lead"), member("pane-2", "impl-1")]));
    process.terminal = 7;
    process.failed = true;
    expect(await owner.reassign("ws-a", "pane-1", "pane-2", "reviewer-1")).toEqual({ ok: false, refusal: { kind: "launchFailed" } });
    expect(project()?.panes[1].team.role).toBe("reviewer-1");
  });

  it("changes the assignment and clears the old conversation in one write after stopping", async () => {
    const { carry, actions, store, project } = rig();
    await carry(addProject);
    await carry(team([member("pane-1", "lead"), member("pane-2", "impl-1")]));
    actions.setPaneSession("ws-a", "pane-2", { id: "old", boundAt: "now" });
    const seen: [string | undefined, string | undefined][] = [];
    const stop = store.subscribe(() => {
      const member = project()?.panes.find((pane) => pane.id === "pane-2");
      seen.push([member?.team.role, member?.session?.id]);
    });
    const cmd: Cmd = {
      kind: "assignSeat", project: "ws-a", pane: "pane-2",
      assignment: { caller: "pane-1", from: "impl-1", fromRoleId: null, role: "reviewer-1", terminal: 22, activity: "ready" },
    };
    expect((await carry(cmd)).kind).toBe("applied");
    stop();
    expect(seen).toEqual([["reviewer-1", undefined]]);
    expect(store.getSnapshot().journal.records["ws-a"]?.find((row) => row.sessionId === "old")?.state).toBe("closed");
    actions.setPaneSession("ws-a", "pane-2", { id: "new", boundAt: "later" });
    expect((await carry(cmd)).kind).toBe("rejected");
    expect(project()?.panes[1].session?.id).toBe("new");
  });

  it("asks the catalog for the member's seat beside every other as it sits, writes it, and every other as it is held", async () => {
    const { carry, roster, owner, project } = rig();
    await carry(addProject);
    await carry(team([member("pane-1", "lead"), member("pane-2", "impl-1"), member("pane-3", "impl-01")]));
    roster.reassign.mockResolvedValueOnce(judged<Reassignment>({ kind: "admitted", seat: at("reviewer-1") }));
    expect(await owner.reassign("ws-a", "pane-1", "pane-2", " Reviewer-1 ")).toEqual(ok("reviewer-1"));
    // The caller's seat as well: the catalog judges its powers.
    expect(roster.reassign).toHaveBeenLastCalledWith(at("lead"), [at("lead"), at("impl-01")], at("impl-1"), " Reviewer-1 ");
    // A member the change is not about keeps its own spelling — the board
    // and mail know it by that.
    expect(project()?.panes.map((pane) => pane.team.role)).toEqual(["lead", "reviewer-1", "impl-01"]);
  });

  it("changes the head to another role at the head's address, every other member keeping the role beside its own", async () => {
    const { carry, roster, owner, project } = rig();
    await carry(addProject);
    await carry(team([member("pane-1", "lead"), member("pane-2", "impl-1")]));
    roster.reassign.mockResolvedValue(judged<Reassignment>({ kind: "admitted", seat: { address: "lead", roleId: "chief" } }));
    expect(await owner.reassign("ws-a", "pane-1", "pane-1", "chief")).toEqual({ ok: true, launch: "stopped", role: "lead", roleId: "chief", team: { id: "team-n", name: "api 1" } });
    expect(roster.reassign).toHaveBeenLastCalledWith(at("lead"), [at("impl-1")], at("lead"), "chief");
    expect(project()?.panes.map((pane) => pane.team)).toEqual([
      { teamId: "team-n", role: "lead", roleId: "chief" },
      { teamId: "team-n", role: "impl-1", roleId: null },
    ]);
    // Back to the built-in: the address stays, the role beside it goes —
    // and a member's role asked of the head is read off its whole seat.
    roster.reassign.mockResolvedValue(judged<Reassignment>({ kind: "admitted", seat: at("lead") }));
    expect((await owner.reassign("ws-a", "pane-1", "pane-1", "lead")).ok).toBe(true);
    expect(roster.reassign).toHaveBeenLastCalledWith({ address: "lead", roleId: "chief" }, [at("impl-1")], { address: "lead", roleId: "chief" }, "lead");
    expect(project()?.panes[0].team).toEqual({ teamId: "team-n", role: "lead", roleId: null });
  });

  it("writes nothing when the catalog refuses the seat or the caller's powers, a member is gone, or the deck does not take it", async () => {
    const { carry, roster, owner, project } = rig();
    await carry(addProject);
    await carry(team([member("pane-1", "lead"), member("pane-2", "impl-1")]));
    const mixed = { why: { kind: "misfit" as const, problem: { kind: "mixed" as const } }, address: "peer-1", open: [] };
    roster.reassign.mockResolvedValueOnce(judged<Reassignment>({ kind: "refused", refusal: mixed }));
    expect(await owner.reassign("ws-a", "pane-1", "pane-2", "peer-1")).toEqual({ ok: false, refusal: { kind: "refused", refusal: mixed } });
    const mayNot = { kind: "mayNot" as const, power: "manageRoster" as const };
    roster.reassign.mockResolvedValueOnce(judged<Reassignment>({ kind: "power", refusal: mayNot }));
    expect(await owner.reassign("ws-a", "pane-2", "pane-1", "reviewer-1")).toEqual({ ok: false, refusal: { kind: "power", refusal: mayNot } });
    expect(await owner.reassign("ws-a", "pane-1", "pane-9", "impl-2")).toEqual({ ok: false, refusal: { kind: "gone" } });
    expect(await owner.reassign("ws-a", "pane-9", "pane-2", "impl-2")).toEqual({ ok: false, refusal: { kind: "gone" } });
    // An answer the deck refuses to write — a blank address — is no change.
    roster.reassign.mockResolvedValueOnce(judged<Reassignment>({ kind: "admitted", seat: at(" ") }));
    expect(await owner.reassign("ws-a", "pane-1", "pane-2", "impl-2")).toEqual({ ok: false, refusal: { kind: "notTaken" } });
    expect(project()?.panes.map((pane) => pane.team.role)).toEqual(["lead", "impl-1"]);
  });

  it("refuses a member of another team than the caller's, by name, asking the catalog nothing", async () => {
    const { carry, roster, owner } = rig();
    await carry(addProject);
    await carry(team([member("pane-1", "lead")]));
    await carry(team([member("pane-2", "lead")], "team-m", 2));
    expect(await owner.reassign("ws-a", "pane-1", "pane-2", "impl-1")).toEqual({ ok: false, refusal: { kind: "elsewhere", team: "api 2", mine: "api 1" } });
    expect(roster.reassign).not.toHaveBeenCalled();
  });

  it("waits its turn in the owner's queue, and reads the team — and whose it is — as they stand then", async () => {
    const { carry, roster, owner, project } = rig();
    await carry(addProject);
    await carry(rootTeam);
    await carry(team([member("pane-1", "lead"), member("pane-2", "impl-1")]));
    const answer = held<Judged<Admission>>();
    roster.carry.mockReturnValueOnce(answer.promise);
    // The caller is moved off its team ahead of its own ask.
    const moving = carry({ kind: "movePane", project: "ws-a", pane: "pane-1", to: "team-root", role: null });
    const reassigning = owner.reassign("ws-a", "pane-1", "pane-2", "reviewer-1");
    await Promise.resolve();
    expect(roster.reassign).not.toHaveBeenCalled();
    answer.give(judged<Admission>({ kind: "admitted", seat: at("lead") }));
    await moving;
    expect(await reassigning).toMatchObject({ ok: false, refusal: { kind: "elsewhere" } });
    expect(project()?.panes.find((pane) => pane.id === "pane-2")?.team.role).toBe("impl-1");
  });

  it("writes under the team's name as it is once the catalog answered — a rename meanwhile stands", async () => {
    const { carry, roster, owner, actions, project } = rig();
    await carry(addProject);
    await carry(team([member("pane-1", "lead"), member("pane-2", "impl-1")]));
    const answer = held<Judged<Reassignment>>();
    roster.reassign.mockReturnValueOnce(answer.promise);
    const reassigning = owner.reassign("ws-a", "pane-1", "pane-2", "reviewer-1");
    await Promise.resolve();
    actions.renameTeam("ws-a", "team-n", "platform");
    answer.give(judged<Reassignment>({ kind: "admitted", seat: at("reviewer-1") }));
    expect(await reassigning).toEqual({ ok: true, launch: "stopped", role: "reviewer-1", roleId: null, team: { id: "team-n", name: "platform" } });
    const after = project();
    expect(after && findTeam(after, "team-n")?.name).toBe("platform");
    expect(after?.panes.find((pane) => pane.id === "pane-2")?.team.role).toBe("reviewer-1");
  });
});

describe("a start's change of a pane's marker", () => {
  const SESSION = { agent: "claude", session: "s-1" };

  /** pane-1 on ws-a's team, on conversation s-1 when `bound`, marked
   * `idle` — and the command for it as the facts name it now. */
  async function wakeRig(idle: PaneIdle | undefined, bound = false) {
    const deck = rig();
    await deck.carry(addProject);
    await deck.carry(team([member("pane-1", "lead", bound ? { session: { id: "s-1" } } : {})]));
    const now = deck.store.getSnapshot();
    const marked = (pane: Pane): Pane => (idle ? { ...pane, idle } : pane);
    deck.actions.hydrate({ ...now, projects: now.projects.map((project) => ({ ...project, panes: project.panes.map(marked) })) });
    const pane = () => deck.project()?.panes.find((candidate) => candidate.id === "pane-1");
    const target = () => ({ project: "ws-a", instance: deck.project()?.instance ?? "", pane: "pane-1", run: 5, input: deck.facts.current().panes["pane-1"].input });
    const stale = (): Outcome => ({ kind: "start", result: { kind: "stale", seq: deck.facts.seq() } });
    const setWake = (edit: WakeEdit, expected: StartIdle, conversation: SessionKey | null = bound ? SESSION : null, at = target()) =>
      deck.carry({ kind: "setWake", target: at, edit, expected, conversation });
    return { ...deck, pane, target, stale, setWake };
  }

  it("releases the old binding only after its bound is on disk and never clears a later conversation on replay", async () => {
    const deck = await wakeRig({ reason: "parked" }, true);
    const start = { kind: "fixed", cwd: "/old", branch: "before" } as const;
    const before = deck.store.getSnapshot();
    deck.actions.hydrate({
      ...before,
      projects: before.projects.map((project) => ({ ...project, panes: project.panes.map((pane) => ({ ...pane, start })) })),
    });
    const pane = deck.pane();
    if (!pane) throw new Error("missing pane");
    const cmd: Cmd = {
      kind: "beginFresh",
      change: {
        target: deck.target(), team: pane.team.teamId, assignmentUuid: pane.team.assignmentUuid ?? null,
        from: start.cwd, cwd: "/wt/kd-app-1", branch: "kd/app/1", expected: { kind: "parked" }, conversation: SESSION,
      },
    };
    const refusal = { kind: "rejected", why: { kind: "historyUnavailable" } };
    expect(await deck.carry(cmd)).toEqual(refusal);
    deck.actions.setPaneSession("ws-a", pane.id, { id: SESSION.session, boundAt: "2026-12-01T00:00:00Z" });
    expect(await deck.carry(cmd)).toEqual(refusal);
    expect(deck.pane()).toEqual(pane);
    deck.actions.journalFlushed(deck.store.getSnapshot().journal.tail.length);
    expect(await deck.carry(cmd)).toMatchObject({ kind: "applied" });
    expect(deck.pane()?.start).toEqual({ kind: "fixed", cwd: "/wt/kd-app-1", branch: "kd/app/1" });
    expect(deck.pane()?.session).toBeUndefined();
    expect(deck.store.getSnapshot().journal.records["ws-a"]).toContainEqual(expect.objectContaining({
      agent: SESSION.agent, sessionId: SESSION.session, state: "closed", cwd: start.cwd, branch: start.branch,
    }));
    expect(await deck.carry(cmd)).toEqual({ kind: "unchanged", revision: deck.store.revision() });
    deck.actions.setPaneSession("ws-a", pane.id, { id: "another", boundAt: "2026-12-02T00:00:00Z" });
    expect(await deck.carry(cmd)).toEqual(deck.stale());
    expect(deck.pane()?.session?.id).toBe("another");
  });

  it("writes each change as the machine read the pane, and answers the revision it landed at", async () => {
    const parked = await wakeRig({ reason: "parked" });
    expect(await parked.setWake("beginManual", { kind: "parked" })).toEqual({ kind: "applied", revision: parked.store.revision() });
    expect(parked.pane()?.idle).toEqual({ reason: "waking", origin: "manual", from: { reason: "parked" } });
    expect(await parked.setWake("failWake", { kind: "waking", origin: "manual", from: { kind: "parked" } })).toMatchObject({ kind: "applied" });
    expect(parked.pane()?.idle).toEqual({ reason: "parked" });

    const restoring = await wakeRig({ reason: "waking", origin: "restore" });
    expect(await restoring.setWake("park", { kind: "waking", origin: "restore", from: null })).toMatchObject({ kind: "applied" });
    expect(restoring.pane()?.idle).toEqual({ reason: "parked" });

    const rising = await wakeRig({ reason: "waking", origin: "manual" });
    expect(await rising.setWake("clearIdle", { kind: "waking", origin: "manual", from: null })).toMatchObject({ kind: "applied" });
    expect(rising.pane()?.idle).toBeUndefined();
  });

  it("clears the very conversation the machine read — sealed in the journal as history — without moving what the pane's plan is built from", async () => {
    const deck = await wakeRig(undefined, true);
    // Its conversation reported, as a running agent's is: live in the
    // journal.
    deck.actions.setPaneSession("ws-a", "pane-1", { id: "s-1", boundAt: "2026-12-01T00:00:00Z" });
    const record = () => deck.store.getSnapshot().journal.records["ws-a"]?.find((row) => row.sessionId === "s-1");
    expect(record()?.state).toBe("live");
    const input = deck.target().input;
    expect(await deck.setWake("clearConversation", { kind: "ready" })).toMatchObject({ kind: "applied" });
    expect(deck.pane()?.session).toBeUndefined();
    expect(record()?.state).toBe("closed");
    expect(deck.target().input).toBe(input);
  });

  it("lets go of a server pane's binding with no conversation of its own behind it, and leaves the journal's record of that id as it was", async () => {
    const deck = rig();
    await deck.carry(addProject);
    await deck.carry(team([member("pane-1", "lead"), member("pane-2", "impl", { location: { kind: "remote", endpoint: "ws://vps:4500" } })]));
    const boundAt = "2026-12-01T00:00:00Z";
    // The server pane left bound to a conversation a local pane now runs.
    const now = deck.store.getSnapshot();
    const left = (pane: Pane): Pane => (pane.id === "pane-2" ? { ...pane, session: { id: "s-1", boundAt } } : pane);
    deck.actions.hydrate({ ...now, projects: now.projects.map((project) => ({ ...project, panes: project.panes.map(left) })) });
    deck.actions.setPaneSession("ws-a", "pane-1", { id: "s-1", boundAt });
    const record = () => deck.store.getSnapshot().journal.records["ws-a"]?.find((row) => row.sessionId === "s-1");
    expect(record()?.state).toBe("live");
    const pane = (id: string) => deck.project()?.panes.find((candidate) => candidate.id === id);
    const target = { project: "ws-a", instance: deck.project()?.instance ?? "", pane: "pane-2", run: 5, input: deck.facts.current().panes["pane-2"].input };
    expect(await deck.carry({ kind: "setWake", target, edit: "clearConversation", expected: { kind: "ready" }, conversation: null })).toMatchObject({ kind: "applied" });
    expect(pane("pane-2")?.session).toBeUndefined();
    expect(pane("pane-1")?.session?.id).toBe("s-1");
    expect(record()?.state).toBe("live");
  });

  it("writes nothing, and is stale as of the newest facts, when the pane is not as the machine read it", async () => {
    const deck = await wakeRig({ reason: "parked" }, true);
    const was = deck.store.revision();
    // Another marker, another conversation, another life of the project,
    // other plan inputs, the pane gone.
    expect(await deck.setWake("beginManual", { kind: "ready" })).toEqual(deck.stale());
    expect(await deck.setWake("clearConversation", { kind: "parked" }, { agent: "claude", session: "s-0" })).toEqual(deck.stale());
    expect(await deck.setWake("beginManual", { kind: "parked" }, SESSION, { ...deck.target(), instance: "another-life" })).toEqual(deck.stale());
    expect(await deck.setWake("beginManual", { kind: "parked" }, SESSION, { ...deck.target(), input: deck.target().input + 1 })).toEqual(deck.stale());
    expect(await deck.setWake("beginManual", { kind: "parked" }, SESSION, { ...deck.target(), pane: "pane-9" })).toEqual(deck.stale());
    expect(deck.store.revision()).toBe(was);
    expect(deck.pane()?.idle).toEqual({ reason: "parked" });
    expect(deck.pane()?.session?.id).toBe("s-1");
  });

  it("writes nothing for a command the machine took back, and finds one written before a restart not to write again", async () => {
    const deck = await wakeRig({ reason: "parked" });
    deck.asked.due = false;
    expect(await deck.setWake("beginManual", { kind: "parked" })).toEqual(deck.stale());
    expect(deck.pane()?.idle).toEqual({ reason: "parked" });
    deck.asked.due = true;
    expect(await deck.setWake("beginManual", { kind: "parked" })).toMatchObject({ kind: "applied" });
    const was = deck.store.revision();
    // Asked again after a restart: the change is there, and the newest facts
    // show it.
    expect(await deck.setWake("beginManual", { kind: "parked" })).toEqual(deck.stale());
    expect(deck.store.revision()).toBe(was);
  });

  /** The machine takes the command back right after its write is planned,
   * while the write waits for its frames: the deck does not move. */
  function takenBackWhileWaiting(deck: { asked: { due: boolean } }) {
    let taken = false;
    let asked = false;
    Object.defineProperty(deck.asked, "due", {
      get() {
        if (!asked) {
          asked = true;
          queueMicrotask(() => (taken = true));
        }
        return !taken;
      },
    });
  }

  it("writes nothing for a command the machine took back while its write waited, though the deck did not move", async () => {
    const deck = await wakeRig({ reason: "parked" });
    const was = deck.store.revision();
    takenBackWhileWaiting(deck);
    expect(await deck.setWake("beginManual", { kind: "parked" })).toEqual(deck.stale());
    expect(deck.store.revision()).toBe(was);
    expect(deck.pane()?.idle).toEqual({ reason: "parked" });
  });

  it("takes a clearing for the machine's own only once it lands: one that did not leaves a later clearing a move of the plan's inputs", async () => {
    const deck = await wakeRig(undefined, true);
    const input = deck.target().input;
    takenBackWhileWaiting(deck);
    expect(await deck.setWake("clearConversation", { kind: "ready" })).toEqual(deck.stale());
    expect(deck.pane()?.session?.id).toBe("s-1");
    // The person resets the conversation themselves.
    deck.actions.resetPaneSession("ws-a", "pane-1");
    expect(deck.target().input).toBe(input + 1);
  });
});
