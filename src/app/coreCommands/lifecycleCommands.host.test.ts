// @vitest-environment happy-dom
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, renameSync, rmdirSync, unlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { act } from "react";
import { flushed } from "../../testing/host/stage";
import { afterEach, describe, expect, it } from "vitest";
import type { CommandArgs, RawArgs } from "../../domain/commands";
import { createFailed, type Project } from "../../domain/deck";
import type { Shape } from "../../ipc/generated/roles/Shape";
import { locationFor } from "../../ipc/lifecycle";
import { rolesSession } from "../../ipc/roleSession";
import { refusalText } from "../../presentation/lifecycleWords";
import { roleFormsOf } from "../../presentation/roleInstructions";
import { shipped } from "../../ipc/generated/roles/catalogExamples";
import { rolesChange } from "../../ipc/roles";
import { unresolvedWords, type Unresolved } from "../../presentation/mailWords";
import { formFaultWords, powerRefusalWords, roleNotDoneWords } from "../../presentation/roleCatalogWords";
import { controlRefusalWords, reassignRefusalWords, spawnRefusalWords } from "../../presentation/rosterWords";
import type { useAppCloseFlow as UseAppCloseFlow } from "../useApplicationUi";
import { callsOf, useHost } from "../../testing/host/host";
import { startDeck, type Answer, type Deck } from "../../testing/host/deck";
import { mountInPage } from "../../testing/host/page";
import { STUB_AGENT, type StubAgentControl } from "../../testing/host/stubPlugin";

/** What the app's close flow holds. */
type CloseFlow = ReturnType<typeof UseAppCloseFlow>;

/**
 * The commands an agent drives the deck's lifecycle with, end to end on the
 * app itself: each call is an agent's, sent from its pane through the deck's
 * MCP socket — judged by the socket door, run by the page's projection on its
 * command registry — to the machine. What it starts, stops, makes or removes
 * is checked where it happens: on the deck, in the machine's word, in a
 * process, on disk.
 */
describe("the agents' lifecycle commands, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;
  let unmount: (() => void) | null = null;

  afterEach(() => {
    unmount?.();
    unmount = null;
    deck?.dispose();
    deck = null;
  });

  const open = async (told: Partial<StubAgentControl> = {}) => (deck = await startDeck(host(), told));
  const until = (label: string, ok: () => boolean, ms = 15_000) => host().until(label, ok, ms);
  // The stub binds its conversation before it reports ready. A role change
  // can return "running" between those two reports.
  const readyToReassign = (d: Deck, paneId: string, previous: number | null = null) =>
    until(`${paneId} ready for a role change`, () =>
      d.slot(paneId) === "live" && d.session(paneId) !== previous && d.settled() &&
      d.runtime.statusTracker.getSnapshot().panes.get(paneId)?.state === "ready");

  /** Commands as one agent calls them. */
  type Ask = (id: string, args: RawArgs) => Promise<Answer>;
  const asAgent = (d: Deck, paneId: string): Ask => async (id, args) => {
    const answer = await d.ask(paneId, id, args);
    // It ran as that agent's pane, as the journal keeps every call.
    const journal = d.journal();
    expect(journal[journal.length - 1]).toMatchObject({ commandId: id, source: { kind: "external", client: "mcp", pane: { id: paneId } } });
    return answer;
  };
  async function savedBindings(d: Deck) {
    await flushed(host(), d);
    await d.deckSaved();
    await until("the previous bindings are published", () => d.decided());
  }

  /** The agent a scenario's calls come from when the scenario has none of
   * its own: a lead in a project of its own, so the scenario's project keeps
   * its one folder to itself, up and bound. */
  async function driver(d: Deck): Promise<Ask> {
    const folder = join(host().home, "driver");
    mkdirSync(folder, { recursive: true });
    const shown = d.project().id;
    const own = await d.anotherProject("driver", folder);
    d.runtime.deckStore.dispatch({ type: "selectProject", id: shown });
    const paneId = await d.addAgent({ role: "lead", project: own });
    await d.upAndBound(paneId);
    await savedBindings(d);
    return asAgent(d, paneId);
  }

  /** A lead and a member of its team, both up and bound, and commands as
   * the lead calls them. */
  async function ledUp(d: Deck) {
    const { project, paneId: lead } = await d.agentUp();
    const team = d.pane(lead).team.teamId;
    const member = await d.memberUp(team, "impl-1");
    return { project, lead, team, member, session: await d.upAndBound(member), ask: asAgent(d, lead) };
  }
  /** A command as the person calls it through a plugin, as by voice. */
  const asPerson = async (d: Deck, id: string, args: CommandArgs) => {
    if (d.stub.commands === null) throw new Error("the stub plugin is not active");
    return d.stub.commands.execute(id, args);
  };
  /** A command that ends its own caller: its answer may never reach it. */
  const lastWord = (d: Deck, paneId: string, id: string, args: RawArgs) => void d.ask(paneId, id, args).catch(() => {});

  /** What a command answered, when it was carried out. */
  function answered(result: Answer): object {
    if (!result.ok) throw new Error(`refused: ${result.error.message}`);
    if (typeof result.value !== "object" || result.value === null) throw new Error(`answered no fields: ${JSON.stringify(result.value)}`);
    return result.value;
  }
  /** A text field of an answer. */
  function text(value: object, field: string): string {
    const found: unknown = Reflect.get(value, field);
    if (typeof found !== "string") throw new Error(`no ${field} in ${JSON.stringify(value)}`);
    return found;
  }
  /** The worktree an answer names. */
  function worktreeIn(value: object): { path: string; branch: string } {
    const worktree: unknown = Reflect.get(value, "worktree");
    if (typeof worktree !== "object" || worktree === null) throw new Error(`no worktree in ${JSON.stringify(value)}`);
    return { path: text(worktree, "path"), branch: text(worktree, "branch") };
  }
  /** Why a command was refused. */
  function refused(result: Answer): string {
    if (result.ok) throw new Error(`carried out: ${JSON.stringify(result.value)}`);
    return result.error.message;
  }

  function confirmation(message: string): string {
    const value = message.match(/^Retry with shared: true and shareConfirmation: "(v1-[a-f0-9]{64})"/)?.[1];
    if (!value) throw new Error(`no share confirmation in ${message}`);
    return value;
  }

  const teamNamed = (project: Project, name: string) => (project.teams ?? []).find((team) => team.name === name);
  const panesOf = (project: Project, teamId: string) => project.panes.filter((pane) => pane.team.teamId === teamId);
  const attachedAt = (d: Deck, teamId: string) => {
    const location = (d.project().teams ?? []).find((team) => team.id === teamId)?.location;
    return location?.kind === "attached" ? location.cwd : null;
  };
  const branches = () => execFileSync("git", ["branch", "--list", "--format=%(refname:short)"], { cwd: host().work, encoding: "utf8" });

  /** Mount the app's UI in the deck's page through the hooks
   * `useAppController` binds it with: the agents the plugins declare, which
   * a command names an agent type against, and the app's close flow — a
   * close the person asks for by voice opens their dialog, and the row
   * answers it as the person. The windows a command could open are not this suite's,
   * and open nothing. */
  async function uiOn(d: Deck) {
    const { useAppCloseFlow, useApplicationUiBinding } = await import("../useApplicationUi");
    const { useTeamSuspendFlow } = await import("../useTeamSuspendFlow");
    const { useDeck } = await import("../useDeck");
    const { useAgentsFrom } = await import("../useAgents");
    const { useAgentRunView } = await import("../useAgentRunView");
    const alerts: string[] = [];
    const pushAlert = (title: string, message: string) => alerts.push(`${title}: ${message}`);
    const mounted = await mountInPage(d, () => {
      const shown = useDeck(d.runtime.deckStore);
      const { agents } = useAgentsFrom(d.runtime.plugins);
      const view = useAgentRunView(d.runtime.orchestrator);
      const flow: CloseFlow = useAppCloseFlow(d.runtime, shown, view.blocked, pushAlert);
      const pause = useTeamSuspendFlow({
        projects: shown.projects,
        agents,
        activities: d.runtime.statusTracker.getSnapshot().panes,
        teamActs: d.runtime.orchestrator.teamActs,
        suspendTeam: d.runtime.orchestrator.suspendTeam,
        onRefused: (message) => alerts.push(message),
      });
      useApplicationUiBinding(d.runtime.application, {
        agents,
        openSettings: () => false,
        openStats: () => false,
        selectWeek: () => {},
        canOpenDialog: false,
        showReview: () => {},
        canOpenTasks: false,
        openTasks: () => false,
        pushAlert,
        requestCloseAgent: flow.requestCloseAgent,
        requestSuspendTeam: pause.request,
        requestDisbandTeam: flow.requestDisbandTeam,
        setCreating: () => {},
      });
      return { ...flow, pause };
    });
    unmount = mounted.unmount;
    return { flow: mounted.current, alerts };
  }

  it("requires an explicit path even for a single folder and never creates a worktree", async () => {
    const d = await open();
    const h = host();
    d.gitRepo();
    const project = await d.projectUp();
    await uiOn(d);
    const ask = await driver(d);
    const args = { project: project.id, agentType: STUB_AGENT, model: "cli-default", role: "lead" };
    const disk = () => ({
      branches: branches(),
      trees: execFileSync("git", ["worktree", "list", "--porcelain"], { cwd: h.work, encoding: "utf8" }),
      files: readdirSync(h.trees),
    });
    const before = disk();
    const mark = h.tape.length;
    expect(d.project().folders.map(({ path }) => path)).toEqual([h.work]);
    expect(refused(await ask("team.create", args))).toContain("directory");
    for (const directory of ["", "root"]) {
      expect(refused(await ask("team.create", { ...args, directory }))).toBe(refusalText({ kind: "directoryRequired" }));
    }
    refused(await ask("team.create", { ...args, directory: h.home }));
    refused(await ask("team.create", { ...args, directory: h.work + " " }));
    expect(d.project().folders.map(({ path }) => path)).toEqual([h.work]);
    expect(d.project().teams ?? []).toEqual([]);
    expect(d.project().panes).toEqual([]);
    expect(callsOf(h, "pty_open", mark)).toEqual([]);
    expect(callsOf(h, "lifecycle_intent", mark)).toEqual([]);
    expect(disk()).toEqual(before);

    const made = answered(await ask("team.create", { ...args, directory: h.work }));
    const pane = text(made, "paneId");
    await d.upAndBound(pane);
    expect(attachedAt(d, text(made, "teamId"))).toBe(h.work);
    expect(d.launches(pane).map(({ cwd }) => cwd)).toEqual([h.work]);
    expect(disk()).toEqual(before);
  });

  it("lists and starts explicit MCP paths only with an unambiguous project folder", async () => {
    const h = host();
    const kernel = join(h.work, "kernel");
    const k0 = join(h.work, "k0");
    const k0Tree = join(h.trees, "k0-debug");
    const driverFolder = join(h.work, "driver");
    const git = (cwd: string, ...args: string[]) => execFileSync("git", args, {
      cwd, env: { PATH: process.env.PATH, HOME: h.home, GIT_CONFIG_NOSYSTEM: "1" }, encoding: "utf8",
    }).trim();
    for (const [repo, branch] of [[kernel, "kernel-main"], [k0, "k0-main"]]) {
      mkdirSync(repo);
      git(repo, "init", "-q", "-b", branch);
      git(repo, "-c", "user.name=kd", "-c", "user.email=kd@localhost", "commit", "-q", "--allow-empty", "-m", branch);
    }
    git(k0, "worktree", "add", "-q", "-b", "review", k0Tree);
    const drivers = join(k0, "drivers");
    mkdirSync(drivers);
    const sameRepo = [{ id: "k0", path: k0 }, { id: "drivers", path: drivers }];
    mkdirSync(driverFolder);
    writeFileSync(join(h.home, "deck.json"), JSON.stringify({
      version: 19, minVersion: 19, activeId: "ws-1",
      workspaces: [{
        id: "ws-1", name: "Mi Pad", cwd: kernel, worktreeBaseDir: h.trees,
        folders: [{ id: "kernel", path: kernel }, { id: "k0", path: k0 }], panes: [],
      }, {
        id: "ws-2", name: "Driver", cwd: driverFolder, worktreeBaseDir: null,
        folders: [{ id: "root", path: driverFolder }], panes: [],
      }, {
        id: "ws-3", name: "Overlap", cwd: k0, worktreeBaseDir: null, folders: sameRepo, panes: [],
      }, {
        id: "ws-4", name: "Reversed", cwd: drivers, worktreeBaseDir: null, folders: [...sameRepo].reverse(), panes: [],
      }],
    }));
    const d = await open();
    await uiOn(d);
    const project = d.project();
    const caller = d.runtime.deckStore.getSnapshot().projects.find(({ id }) => id === "ws-2");
    if (!caller) throw new Error("driver project is missing");
    const driverPane = await d.addAgent({ project: caller, role: "lead" });
    await d.upAndBound(driverPane);
    await savedBindings(d);
    const ask = asAgent(d, driverPane);
    const gitState = (repo: string) => [git(repo, "show-ref"), git(repo, "worktree", "list", "--porcelain")];
    const beforeKernel = gitState(kernel);
    const beforeK0 = gitState(k0);
    const mark = h.tape.length;
    expect(answered(await ask("project.list", {}))).toContainEqual(expect.objectContaining({
      id: project.id, folders: [{ id: "kernel", path: kernel }, { id: "k0", path: k0 }],
    }));
    expect(callsOf(h, "lifecycle_mcp_worktrees", mark)).toEqual([]);
    const list = (worktrees: string) => ask("project.list", { worktrees });
    expect(answered(await list(project.name))).toContainEqual(expect.objectContaining({
      id: project.id, worktrees: [k0Tree],
    }));
    const args = { project: project.id, agentType: STUB_AGENT, model: "cli-default", role: "lead" };
    for (const project of ["ws-3", "ws-4"]) {
      expect(answered(await list(project))).toContainEqual(expect.objectContaining({ id: project, worktrees: [] }));
      expect(refused(await ask("team.create", { ...args, project, directory: k0Tree })))
        .toBe(refusalText({ kind: "ambiguousDirectory", path: k0Tree }));
    }

    // A reply already on its way from Git cannot outlive the source folder.
    const overlap = d.runtime.deckStore.getSnapshot().projects.find(({ id }) => id === "ws-3");
    if (!overlap) throw new Error("overlap project is missing");
    expect(await d.runtime.orchestrator.detachFolder(overlap, "drivers")).toMatchObject({ kind: "accepted" });
    await savedBindings(d);
    expect(answered(await list(overlap.id))).toContainEqual(expect.objectContaining({ id: overlap.id, worktrees: [k0Tree] }));
    const held = h.hold({ reply: "lifecycle_mcp_worktrees" });
    const reading = list(overlap.id);
    try {
      await held.caught;
      expect(await d.runtime.orchestrator.detachFolder(overlap, "k0")).toMatchObject({ kind: "accepted" });
      await savedBindings(d);
    } finally {
      held.release();
    }
    refused(await reading);
    const empty = h.tape.length;
    refused(await ask("team.create", { ...args, project: overlap.id, directory: k0 }));
    expect(answered(await list(overlap.id))).toContainEqual(expect.objectContaining({
      id: overlap.id, folders: [], worktrees: [], teams: [], panes: [],
    }));
    expect(callsOf(h, "lifecycle_intent", empty)).toEqual([]);
    expect(callsOf(h, "pty_open", empty)).toEqual([]);

    const create = (name: string, directory: string) => ask("team.create", { ...args, name, directory });
    const cwd = async (made: object, path: string, source: object) => {
      const pane = text(made, "paneId");
      await d.upAndBound(pane);
      await d.type(pane, "pwd");
      await until(`the first member runs in ${path}`, () => d.output(pane).includes(`stub: cwd ${path}`));
      expect(teamNamed(d.project(), text(made, "name"))?.source).toMatchObject(source);
      await savedBindings(d);
    };
    const offline = join(h.work, "kernel-offline");
    renameSync(kernel, offline);
    try {
      await cwd(answered(await create("k0", k0)), k0, { folderId: "k0" });
    } finally {
      renameSync(offline, kernel);
    }

    // Of two folders none is taken for a caller that names no directory.
    refused(await ask("team.create", { ...args, name: "unplaced" }));
    expect(teamNamed(d.project(), "unplaced")).toBeUndefined();

    await cwd(answered(await create("kernel", kernel)), kernel, { folderId: "kernel" });
    expect(gitState(k0)).toEqual(beforeK0);
    const begin = h.hold({ request: "lifecycle_begin_detach" });
    const stale = create("stale", k0Tree);
    await begin.caught;
    git(k0Tree, "switch", "-q", "-c", "moved");
    begin.release();
    refused(await stale);
    expect(teamNamed(d.project(), "stale")).toBeUndefined();
    expect(d.project().panes).toHaveLength(2);
    refused(await create("outside", driverFolder));
    expect(teamNamed(d.project(), "outside")).toBeUndefined();

    const afterSwitch = gitState(k0);
    await cwd(answered(await create("review", k0Tree)), k0Tree, { folderId: "k0", registration: expect.any(Object) });
    expect(gitState(kernel)).toEqual(beforeKernel);
    expect(gitState(k0)).toEqual(afterSwitch);
  });

  it("team.create shares only the checkout and users confirmed through MCP", async () => {
    const d = await open();
    d.gitRepo();
    const project = await d.projectUp();
    await uiOn(d);
    const ask = await driver(d);
    const args = { project: project.id, directory: host().work, name: "shared", agentType: STUB_AGENT, model: "cli-default", role: "lead" };
    const create = (shareConfirmation?: string, shared = true) => ask("team.create", {
      ...args, shared, ...(shareConfirmation && { shareConfirmation }),
    });
    const first = answered(await ask("team.create", { ...args, name: "first" }));
    const firstPane = text(first, "paneId");
    const firstTeam = text(first, "teamId");
    expect(panesOf(d.project(), firstTeam).map(({ id, team }) => [id, team.role])).toEqual([[firstPane, "lead"]]);
    await d.upAndBound(firstPane);
    await savedBindings(d);

    const effects = () => ({
      teams: d.project().teams?.map(({ id }) => id),
      panes: d.project().panes.map(({ id }) => id),
      intents: d.intents().length,
    });
    const before = effects();
    const shown = refused(await create());
    expect(shown).toContain(firstTeam);
    const initial = confirmation(shown);
    expect(confirmation(refused(await create(initial, false)))).toBe(initial);
    expect(effects()).toEqual(before);

    // Another team can join before this caller answers. Use an empty team so
    // disbanding it later removes its use of the checkout.
    const folder = d.project().folders.find(({ path }) => path === host().work);
    if (!folder) throw new Error("no project folder");
    const target = await d.runtime.previewTeamTarget(d.project(), folder.id, { kind: "main" });
    if (target.kind !== "ready") throw new Error(JSON.stringify(target));
    const extra = await d.runtime.orchestrator.createTeam({
      project, name: "second", site: { kind: "checked", checked: target.checked, users: target.users, share: true },
    });
    if (extra.kind !== "accepted" || extra.minted.team === null) throw new Error(JSON.stringify(extra));
    const extraTeam = extra.minted.team;
    await until("the second team is attached", () => attachedAt(d, extraTeam) === host().work);
    await savedBindings(d);

    const withTwoUsers = effects();
    const added = refused(await create(initial));
    expect(added).toContain(firstTeam);
    expect(added).toContain(extraTeam);
    expect(confirmation(added)).not.toBe(initial);
    expect(effects()).toEqual(withTwoUsers);

    const closing = host().tape.length;
    const closed = await d.runtime.orchestrator.close({
      project, kind: "team", teamId: extraTeam, consent: { stops: [], folders: [], tickets: [] },
    });
    expect(closed.kind).toBe("accepted");
    await until("the second team is gone", () => !d.project().teams?.some(({ id }) => id === extraTeam));
    await until("the disband is over", () => d.over(closing));
    await savedBindings(d);

    const withOneUser = effects();
    const removed = refused(await create(confirmation(added)));
    expect(removed).toContain(firstTeam);
    expect(removed).not.toContain(extraTeam);
    expect(effects()).toEqual(withOneUser);

    // Same directory and users, different checked-out branch.
    execFileSync("git", ["switch", "-q", "-c", "share-next"], {
      cwd: host().work, env: { PATH: process.env.PATH, HOME: host().home, GIT_CONFIG_NOSYSTEM: "1" },
    });
    const switched = refused(await create(confirmation(removed)));
    expect(switched).toContain("share-next");
    expect(confirmation(switched)).not.toBe(confirmation(removed));
    expect(effects()).toEqual(withOneUser);

    // A folder gone from a parent that is still there is independent of this
    // checkout. With the parent gone too, where it leads cannot be verified.
    const volume = join(host().home, "volume");
    const unavailable = join(volume, "unavailable");
    const moved = join(host().home, "moved");
    mkdirSync(unavailable, { recursive: true });
    expect((await d.runtime.orchestrator.addFolder(project, unavailable)).kind).toBe("accepted");
    await until("it is a folder of the project", () => d.project().folders.some(({ path }) => path === unavailable) && d.settled());
    const offline = await d.runtime.orchestrator.createTeam({
      project, name: "offline", site: { kind: "existing", cwd: unavailable },
    });
    if (offline.kind !== "accepted" || offline.minted.team === null) throw new Error(JSON.stringify(offline));
    const offlineTeam = offline.minted.team;
    await until("the third team is attached", () => attachedAt(d, offlineTeam) === unavailable);
    await savedBindings(d);
    const beforeUnknown = effects();
    renameSync(volume, moved);
    try {
      expect(refused(await create(confirmation(switched)))).toBe("KeepDeck could not verify who uses this directory. Check the project and try again.");
      expect(effects()).toEqual(beforeUnknown);
    } finally {
      renameSync(moved, volume);
    }

    const shared = answered(await create(confirmation(switched)));
    const pane = text(shared, "paneId");
    await d.upAndBound(pane);
    expect(attachedAt(d, text(shared, "teamId"))).toBe(host().work);
    expect(d.launches(pane).map(({ cwd }) => cwd)).toEqual([host().work]);
  });

  it("team.create lands no team when its first agent cannot be seated", async () => {
    const d = await open();
    const project = await d.projectUp();
    await uiOn(d);
    const ask = await driver(d);
    const teams = d.project().teams?.length ?? 0;
    expect(refused(await ask("team.create", { project: project.id, directory: host().work, name: "odd", agentType: STUB_AGENT, model: "cli-default", role: "wizard" }))).toContain("wizard");
    expect(d.project().teams?.length ?? 0).toBe(teams);
    expect(teamNamed(d.project(), "odd")).toBeUndefined();
  });

  it("team.add puts an agent on a team where the team runs, and refuses a role the team already has", async () => {
    const d = await open();
    const { project, paneId: lead } = await d.agentUp();
    const teamId = d.pane(lead).team.teamId;
    await uiOn(d);
    // The lead puts the member on its own team.
    const ask = asAgent(d, lead);
    const added = answered(await ask("team.add", { project: project.id, team: teamId, agentType: STUB_AGENT, model: "cli-default", role: "impl-1" }));
    const member = text(added, "paneId");
    await d.upAndBound(member);
    expect(d.pane(member).team.teamId).toBe(teamId);
    expect(d.launches(member).map(({ cwd }) => cwd)).toEqual(d.launches(lead).map(({ cwd }) => cwd));

    const panes = d.project().panes.length;
    expect(refused(await ask("team.add", { project: project.id, team: teamId, agentType: STUB_AGENT, model: "cli-default", role: "lead" }))).toContain('"lead" is taken on that team');
    expect(d.project().panes).toHaveLength(panes);
  });

  it("team.add from an agent's pane brings the newcomer up in a project not on screen, and leaves the person's view as it was: the selection, the maximize, the project on screen", async () => {
    const d = await open();
    const { project, paneId: lead } = await d.agentUp();
    const teamId = d.pane(lead).team.teamId;
    const impl = await d.memberUp(teamId, "impl-1");
    await uiOn(d);
    // The person's view: the team open, impl-1 maximized, the lead
    // selected — and another project on screen.
    expect(await d.runtime.stageActions.enterTeam(project.id, teamId)).toEqual({ kind: "done" });
    expect(await d.runtime.stageActions.flipMaximized(project.id, impl)).toEqual({ kind: "done" });
    d.runtime.deckStore.dispatch({ type: "selectPane", projectId: project.id, paneId: lead });
    await d.anotherProject("two", host().otherWork);
    const seen = () => {
      const { activeId, viewByProject } = d.runtime.deckStore.getSnapshot();
      return { activeId, view: viewByProject[project.id] };
    };
    const before = seen();
    expect(before.activeId).not.toBe(project.id);
    expect(before.view).toMatchObject({ teamOpen: teamId, focus: [impl], select: lead });

    const added = text(answered(await asAgent(d, lead)("team.add", { project: project.id, team: teamId, agentType: STUB_AGENT, model: "cli-default", role: "impl-2" })), "paneId");
    // Its asker waits for it: it starts though its project is not open.
    await d.upAndBound(added);
    expect(d.pane(added).team.teamId).toBe(teamId);
    expect(seen()).toEqual(before);
  });

  it("two team.add of one role asked at once land under two addresses: judged one after another, each with the team as the one before left it", async () => {
    const d = await open();
    const { project, paneId: lead } = await d.agentUp();
    const teamId = d.pane(lead).team.teamId;
    await uiOn(d);
    const ask = asAgent(d, lead);
    const both = await Promise.all([
      ask("team.add", { project: project.id, team: teamId, agentType: STUB_AGENT, model: "cli-default", role: "impl" }),
      ask("team.add", { project: project.id, team: teamId, agentType: STUB_AGENT, model: "cli-default", role: "impl" }),
    ]);
    const members = both.map((result) => text(answered(result), "paneId"));
    await until("both are on the team", () => members.every((member) => d.project().panes.some((pane) => pane.id === member)));
    expect(members.map((member) => d.pane(member).team.role).sort()).toEqual(["impl-1", "impl-2"]);
  });

  describe("who may start an agent", () => {
    /** What a refused start leaves as it found it: the panes, the teams,
     * and every intent asked of the machine. */
    const untouched = (d: Deck) => ({ panes: d.project().panes.length, teams: (d.project().teams ?? []).length, intents: d.intents().length });
    /** A peer on a flat team in a folder of its own, up and bound: one of the
     * person's own that starts agents, as the built-in peer does not. */
    async function peerUp(d: Deck) {
      const mate: Shape = { place: { kind: "declares", standing: "peer", repeatable: true }, grants: ["manageAgents", "manageBoard"] };
      expect(await rolesChange({ kind: "create", label: "Mate", summary: "shares", core: "", details: "You SHARE.", shape: mate })).toEqual({ kind: "done", id: "mate" });
      const folder = join(host().work, "flat");
      mkdirSync(folder, { recursive: true });
      const peer = await d.addAgent({ role: "mate", site: { kind: "existing", cwd: folder } });
      await d.upAndBound(peer);
      return peer;
    }

    it("a lead must name the agent to start, even in a project with a running agent", async () => {
      const d = await open();
      const { project, paneId: lead } = await d.agentUp();
      await uiOn(d);
      const ask = asAgent(d, lead);
      const before = untouched(d);
      expect(refused(await ask("team.create", { project: project.id, shared: true, directory: host().work, role: "lead" }))).toContain("agentType");
      expect(refused(await ask("team.add", { project: project.id, team: d.pane(lead).team.teamId, role: "impl-1" }))).toContain("agentType");
      expect(untouched(d)).toEqual(before);
    });

    it("refuses an agent whose role does not grant starting agents, through either door, and asks nothing of the machine", async () => {
      const d = await open();
      const { project, paneId: lead } = await d.agentUp();
      const teamId = d.pane(lead).team.teamId;
      await uiOn(d);
      const ask = asAgent(d, await d.memberUp(teamId, "impl-1"));
      const before = untouched(d);
      const words = spawnRefusalWords({ kind: "power", refusal: { kind: "mayNot", power: "manageAgents" } });
      expect(refused(await ask("team.add", { project: project.id, team: teamId, agentType: STUB_AGENT, model: "cli-default", role: "reviewer-1" }))).toBe(words);
      expect(refused(await ask("team.create", { project: project.id, directory: host().work, shared: true, agentType: STUB_AGENT, model: "cli-default", role: "lead" }))).toBe(words);
      expect(untouched(d)).toEqual(before);
    });

    it("refuses a lead adding onto a team that is not its own", async () => {
      const d = await open();
      const { project, paneId: lead } = await d.agentUp();
      const folder = join(host().work, "other");
      mkdirSync(folder, { recursive: true });
      await savedBindings(d);
      const other = await d.teamUp("other", { kind: "existing", cwd: folder });
      await uiOn(d);
      const before = untouched(d);
      expect(refused(await asAgent(d, lead)("team.add", { project: project.id, team: other, agentType: STUB_AGENT, model: "cli-default", role: "lead" }))).toBe(spawnRefusalWords({ kind: "otherTeam" }));
      expect(untouched(d)).toEqual(before);
    });

    it("lets a peer start peers, and nothing that stands otherwise", async () => {
      const d = await open();
      const project = await d.projectUp();
      const peer = await peerUp(d);
      await uiOn(d);
      const ask = asAgent(d, peer);
      const before = untouched(d);
      expect(refused(await ask("team.create", { project: project.id, directory: host().work, agentType: STUB_AGENT, model: "cli-default", role: "lead" }))).toBe(
        spawnRefusalWords({ kind: "otherStanding", own: "peer", asked: "leads" }),
      );
      expect(untouched(d)).toEqual(before);
      const added = text(answered(await ask("team.add", { project: project.id, team: d.pane(peer).team.teamId, agentType: STUB_AGENT, model: "cli-default", role: "mate" })), "paneId");
      expect(d.pane(added).team).toMatchObject({ teamId: d.pane(peer).team.teamId, role: "mate-2" });
    });

    it("refuses a role that grants more than the asker's own, naming what is beyond", async () => {
      const d = await open();
      const project = await d.projectUp();
      const peer = await peerUp(d);
      await uiOn(d);
      // Another that hands out work as well.
      const elder: Shape = { place: { kind: "declares", standing: "peer", repeatable: true }, grants: ["manageAgents", "manageBoard", "assignWork"] };
      expect(await rolesChange({ kind: "create", label: "Elder", summary: "guides", core: "", details: "You GUIDE.", shape: elder })).toEqual({ kind: "done", id: "elder" });
      const before = untouched(d);
      expect(refused(await asAgent(d, peer)("team.add", { project: project.id, team: d.pane(peer).team.teamId, agentType: STUB_AGENT, model: "cli-default", role: "elder" }))).toBe(
        spawnRefusalWords({ kind: "power", refusal: { kind: "beyondOwn", excess: ["assignWork"] } }),
      );
      expect(untouched(d)).toEqual(before);
    });
  });

  describe("who may change a role", () => {
    /** The roles on the deck's first project, by pane. */
    const roles = (d: Deck) => d.project().panes.map((pane) => [pane.id, pane.team.role, pane.team.roleId]);

    it("keeps a turn that began after the role request but before retirement", async () => {
      const d = await open();
      const { paneId: lead } = await d.agentUp();
      const member = await d.memberUp(d.pane(lead).team.teamId, "impl-1");
      await readyToReassign(d, member);
      const session = d.session(member);
      const original = d.pane(member).session;
      const retirement = host().hold({ heard: '"kind":"retireSeat"' });
      const result = asAgent(d, lead)("team.role", { agent: "impl-1", role: "reviewer" });
      try {
        await retirement.caught;
        expect(await d.report(member, { type: "agent.status", payload: { event: "turn-start" } })).toBe(204);
        await until("the original agent is working", () => d.runtime.statusTracker.getSnapshot().panes.get(member)?.state === "working");
      } finally {
        retirement.release();
      }
      expect(refused(await result)).toBe(reassignRefusalWords({ kind: "busy" }, "impl-1", ""));
      expect(d.session(member)).toBe(session);
      expect(d.pane(member).session).toEqual(original);
      expect(d.pane(member).team.role).toBe("impl-1");
      expect(await d.report(member, { type: "agent.status", payload: { event: "waiting", reason: "permission" } })).toBe(204);
      await until("the original reporting channel is still active", () =>
        d.runtime.statusTracker.getSnapshot().panes.get(member)?.state === "waiting");
    });

    it("starts a fresh role on a new terminal and isolates its deliveries from the old terminal", async () => {
      const d = await open();
      const { paneId: lead } = await d.agentUp();
      const member = await d.memberUp(d.pane(lead).team.teamId, "impl-1");
      const original = d.session(member);
      const previous = d.pane(member).session?.id;
      if (!original || !previous) throw new Error("Missing first terminal");
      const ask = asAgent(d, lead);
      answered(await ask("team.role", { agent: "impl-1", role: "impl-2" }));
      expect(d.session(member)).toBe(original);
      expect(d.pane(member).session?.id).toBe(previous);
      await readyToReassign(d, member);
      const result = answered(await ask("team.role", { agent: "impl-2", role: "reviewer" }));
      expect(result).toMatchObject({ launch: "running" });
      const terminal = d.session(member);
      const conversation = d.pane(member).session?.id;
      if (!terminal || !conversation) throw new Error("Missing replacement");
      expect(terminal).not.toBe(original);
      expect(conversation).not.toBe(previous);
      const plan = d.stub.plans[d.stub.plans.length - 1];
      expect(plan.hook).toBe("spawn");
      expect(plan.input.role).toBe(roleFormsOf(shipped, "reviewer").full);
      const observe = (id: number, tokens: number, compacted = false) => rolesSession(member, id, "history", {
        kind: "observe", conversation, compacted, tokens, canDeliver: true,
      });
      expect(await observe(original, 1)).toBeNull();
      const first = await observe(terminal, 10_000);
      expect(first).toEqual({ number: 1, form: "full" });
      expect(await observe(terminal, 10_000)).toBeNull();
      await rolesSession(member, terminal, "history", { kind: "replied", number: 1, delivered: true });
      expect(await observe(terminal, 59_999)).toBeNull();
      expect(await observe(terminal, 60_000)).toEqual({ number: 2, form: "core" });
      expect(await observe(terminal, 500, true)).toEqual({ number: 3, form: "full" });
      await rolesSession(member, terminal, "history", { kind: "replied", number: 2, delivered: true });
      expect(await observe(terminal, 501)).toBeNull();
      await rolesSession(member, terminal, "history", { kind: "replied", number: 3, delivered: false });
      expect(await observe(terminal, 502)).toEqual({ number: 4, form: "full" });
    });

    it("refuses an agent whose role does not grant changing roles, and changes nothing", async () => {
      const d = await open();
      const { paneId: lead } = await d.agentUp();
      const member = await d.memberUp(d.pane(lead).team.teamId, "impl-1");
      const before = roles(d);
      expect(refused(await asAgent(d, member)("team.role", { agent: "lead", role: "reviewer" }))).toBe(
        reassignRefusalWords({ kind: "power", refusal: { kind: "mayNot", power: "manageRoster" } }, "lead", ""),
      );
      expect(roles(d)).toEqual(before);
    });

    it("refuses a role that grants more than the asker's own, and gives one within it", async () => {
      const d = await open();
      // A head of the person's own that changes roles and nothing else, and
      // a working role that runs the board.
      const keeper: Shape = { place: { kind: "implements", pseudonym: "lead" }, grants: ["manageRoster"] };
      const tool: Shape = { place: { kind: "declares", standing: "reports", repeatable: true }, grants: ["manageBoard"] };
      expect(await rolesChange({ kind: "create", label: "Keeper", summary: "keeps it", core: "", details: "You KEEP it.", shape: keeper })).toEqual({ kind: "done", id: "keeper" });
      expect(await rolesChange({ kind: "create", label: "Tool", summary: "tools", core: "", details: "You TOOL.", shape: tool })).toEqual({ kind: "done", id: "tool" });
      await d.projectUp();
      const head = await d.addAgent({ role: "keeper" });
      await d.upAndBound(head);
      const member = await d.memberUp(d.pane(head).team.teamId, "impl-1");
      const ask = asAgent(d, head);
      const before = roles(d);
      expect(refused(await ask("team.role", { agent: "impl-1", role: "tool" }))).toBe(
        reassignRefusalWords({ kind: "power", refusal: { kind: "beyondOwn", excess: ["manageBoard"] } }, "impl-1", ""),
      );
      expect(roles(d)).toEqual(before);
      await readyToReassign(d, member);
      answered(await ask("team.role", { agent: "impl-1", role: "reviewer" }));
      expect(d.pane(member).team.role).toBe("reviewer-1");
    });
  });

  describe("who may make a role", () => {
    /** The role files in the test's KeepDeck home. */
    const roleFiles = () => (existsSync(join(host().home, "roles")) ? readdirSync(join(host().home, "roles")).filter((name) => name.endsWith(".json")) : []);
    const deepReviewer = { label: "Deep Reviewer", summary: "reads deeply", charter: "You READ deeply.", implements: "reviewer", grants: "manageBoard" };

    it("lets a lead make one at a built-in's pseudonym, finds it in roles.list at once, and seats it there", async () => {
      const d = await open();
      const { project, paneId: lead } = await d.agentUp();
      const teamId = d.pane(lead).team.teamId;
      await uiOn(d);
      const ask = asAgent(d, lead);
      // The id is the catalog's, made of the label.
      expect(answered(await ask("roles.create", deepReviewer))).toEqual({ id: "deep-reviewer" });
      // Read right after, it is there. That the page answers only once it
      // holds the role — a catalog that comes late — is held where the
      // catalog's timing is the test's: roleCatalogManager.test.
      const listed = answered(await ask("roles.list", {}));
      expect(Reflect.get(listed, "roles")).toContainEqual(expect.objectContaining({ id: "deep-reviewer", pseudonym: "reviewer", grants: ["manageBoard"], origin: "own" }));
      expect(answered(await ask("roles.read", { id: "deep-reviewer" }))).toMatchObject({ label: "Deep Reviewer", charter: ["You READ deeply."] });
      const added = text(answered(await ask("team.add", { project: project.id, team: teamId, agentType: STUB_AGENT, model: "cli-default", role: "deep-reviewer" })), "paneId");
      expect(d.pane(added).team).toMatchObject({ teamId, role: "reviewer-1", roleId: "deep-reviewer" });
    });

    it("refuses a working role, and a role beyond the asker's own naming what is beyond, and writes nothing", async () => {
      const d = await open();
      // A head of the person's own that makes roles and nothing else.
      const maker: Shape = { place: { kind: "implements", pseudonym: "lead" }, grants: ["createRoles"] };
      expect(await rolesChange({ kind: "create", label: "Maker", summary: "makes roles", core: "", details: "You MAKE roles.", shape: maker })).toEqual({ kind: "done", id: "maker" });
      await d.projectUp();
      const head = await d.addAgent({ role: "maker" });
      await d.upAndBound(head);
      const member = await d.memberUp(d.pane(head).team.teamId, "impl-1");
      const before = roleFiles();
      expect(refused(await asAgent(d, member)("roles.create", deepReviewer))).toBe(
        roleNotDoneWords({ kind: "refused", refusal: { kind: "power", code: { kind: "mayNot", power: "createRoles" } } }),
      );
      expect(refused(await asAgent(d, head)("roles.create", deepReviewer))).toBe(
        roleNotDoneWords({ kind: "refused", refusal: { kind: "power", code: { kind: "beyondOwn", excess: ["manageBoard"] } } }),
      );
      expect(roleFiles()).toEqual(before);
      // Within its own, it makes one.
      expect(answered(await asAgent(d, head)("roles.create", { ...deepReviewer, grants: "" }))).toEqual({ id: "deep-reviewer" });
    });

    it("refuses to make again a role the catalog lost while a pane still holds it", async () => {
      const d = await open();
      const docs: Shape = { place: { kind: "declares", standing: "reports", repeatable: true }, grants: [] };
      expect(await rolesChange({ kind: "create", label: "Docs", summary: "writes", core: "", details: "You WRITE.", shape: docs })).toEqual({ kind: "done", id: "docs" });
      const { paneId: lead } = await d.agentUp();
      const holder = await d.memberUp(d.pane(lead).team.teamId, "docs");
      expect(d.pane(holder).team.role).toBe("docs-1");
      // The person removes it in Settings; its holder stays.
      expect(await rolesChange({ kind: "remove", id: "docs" })).toEqual({ kind: "done", id: "docs" });
      expect(refused(await asAgent(d, lead)("roles.create", { label: "Docs", summary: "writes", charter: "You WRITE." }))).toBe(roleNotDoneWords({ kind: "refused", refusal: { kind: "held" } }));
      expect(roleFiles()).not.toContain("docs.json");
    });

    it("says a fault of the arguments before anything is asked", async () => {
      const d = await open();
      const { paneId: lead } = await d.agentUp();
      const before = roleFiles();
      expect(refused(await asAgent(d, lead)("roles.create", { ...deepReviewer, standing: "peer" }))).toBe(formFaultWords({ kind: "bothPlaces" }));
      expect(roleFiles()).toEqual(before);
    });
  });

  describe("a mail address", () => {
    it("nudges the same process and serves each letter once when the session folder disappears", async () => {
      const d = await open();
      const { paneId: sender } = await d.agentUp();
      const folder = join(host().work, "temporary");
      mkdirSync(folder);
      await savedBindings(d);
      const team = await d.teamUp("temporary", { kind: "existing", cwd: folder });
      const reader = await d.memberUp(team, "lead");
      const session = d.session(reader);
      expect(d.launches(reader)).toMatchObject([{ cwd: folder }]);
      const send = asAgent(d, sender);
      const read = asAgent(d, reader);
      answered(await read("mail.inbox", {})); // collect the team briefing

      // A CLI may still accept input while it can no longer spawn a hook in
      // this directory. The terminal points it to the independent MCP door.
      renameSync(folder, join(host().work, "moved"));
      for (const body of ["first letter", "second letter"]) {
        answered(await send("mail.send", { to: `lead@${team}`, kind: "note", body }));
      }
      await until("the terminal points to the inbox", () => d.output(reader).includes("mail.inbox"));
      expect(d.output(reader)).not.toMatch(/first letter|second letter/);
      expect(answered(await read("mail.inbox", {}))).toMatchObject({
        messages: [{ body: "first letter" }, { body: "second letter" }],
        waiting: 0,
      });
      expect(answered(await read("mail.inbox", {}))).toMatchObject({ messages: [], waiting: 0 });
      expect(d.session(reader)).toBe(session);
    });

    it("is a seat: another team's member is reached by its seat and that team's id, and a team's name or a pane's id names nobody", async () => {
      const d = await open();
      const { paneId: lead } = await d.agentUp();
      const mine = d.pane(lead).team.teamId;
      const mate = await d.memberUp(mine, "impl-1");
      const folder = join(host().work, "other");
      mkdirSync(folder, { recursive: true });
      await savedBindings(d);
      const other = await d.teamUp("other", { kind: "existing", cwd: folder });
      const otherLead = await d.memberUp(other, "lead");
      const asLead = asAgent(d, lead);
      const named = (id: string) => (id === other ? "other" : id);

      // By its seat and its team's id it is reached, and sees the sender the
      // same way.
      answered(await asLead("mail.send", { to: `lead@${other}`, kind: "note", body: "across" }));
      const across = expect.objectContaining({ kind: "note", body: "across", from: expect.objectContaining({ address: `lead@${mine}` }) });
      expect(answered(await asAgent(d, otherLead)("mail.inbox", {}))).toMatchObject({ messages: expect.arrayContaining([across]) });

      // A seat nobody there holds is refused with the addresses that would
      // reach that team, as the sender types them.
      const missing: Unresolved = { kind: "noRoleOnTeam", address: "impl-1", team: other, open: [{ address: "lead", team: other, shown: `lead@${other}` }] };
      expect(refused(await asLead("mail.send", { to: `impl-1@${other}`, kind: "note", body: "nobody" }))).toBe(unresolvedWords(missing, named));
      // A team's name is no id; a pane's id is no seat.
      expect(refused(await asLead("mail.send", { to: "lead@other", kind: "note", body: "by name" }))).toBe(unresolvedWords({ kind: "noTeam", given: "other" }, named));
      const mates = [{ address: "impl-1", team: mine, shown: "impl-1" }];
      expect(refused(await asLead("mail.send", { to: otherLead, kind: "note", body: "by pane" }))).toBe(unresolvedWords({ kind: "noRoleHere", address: otherLead, team: mine, open: mates }, named));
      // Nor does a door on a member take a pane's id.
      expect(refused(await asLead("team.role", { agent: mate, role: "reviewer" }))).toBe(unresolvedWords({ kind: "noRoleHere", address: mate, team: mine, open: mates }, named));
      expect(d.pane(mate).team.role).toBe("impl-1");
    });

    it("reaches another project's team by its id and never a team named as that id, and a door on a member stays in its own project", async () => {
      const d = await open();
      const { paneId: lead, project: one } = await d.agentUp();
      const mine = d.pane(lead).team.teamId;
      const two = await d.anotherProject("two", host().otherWork);
      const farLead = await d.addAgent({ role: "lead", project: two });
      await d.upAndBound(farLead);
      const far = d.pane(farLead).team.teamId;
      d.runtime.deckStore.dispatch({ type: "selectProject", id: one.id });
      await until("the first project is open again", () => d.runtime.deckStore.getSnapshot().activeId === one.id);
      // In the sender's own project, a team named as the far team's id,
      // with a lead of its own.
      const folder = join(host().work, "impostor");
      mkdirSync(folder, { recursive: true });
      await savedBindings(d);
      const impostor = await d.teamUp(far, { kind: "existing", cwd: folder }, one);
      const impostorLead = await d.memberUp(impostor, "lead");
      const asLead = asAgent(d, lead);

      answered(await asLead("mail.send", { to: `lead@${far}`, kind: "note", body: "across" }));
      const across = expect.objectContaining({ body: "across", from: expect.objectContaining({ address: `lead@${mine}` }) });
      // Beside each one's briefing.
      expect(answered(await asAgent(d, farLead)("mail.inbox", {}))).toMatchObject({ messages: expect.arrayContaining([across]) });
      expect(answered(await asAgent(d, impostorLead)("mail.inbox", {}))).not.toMatchObject({ messages: expect.arrayContaining([across]) });
      // The far team is no team of the caller's project, whatever a team
      // here is named.
      expect(refused(await asLead("team.role", { agent: `lead@${far}`, role: "reviewer" }))).toBe(unresolvedWords({ kind: "noTeam", given: far }, (id) => id));
      expect(d.pane(farLead).team.role).toBe("lead");
    });
  });

  describe("a role at a built-in's pseudonym", () => {
    it("sits at that one's address: mail to the address reaches it, it does what its own role grants, and a change within the pseudonym keeps the address", async () => {
      const d = await open();
      const deep: Shape = { place: { kind: "implements", pseudonym: "reviewer" }, grants: ["manageBoard"] };
      expect(await rolesChange({ kind: "create", label: "Deep Reviewer", summary: "reads deeply", core: "", details: "You READ deeply.", shape: deep })).toEqual({ kind: "done", id: "deep-reviewer" });
      const { paneId: lead } = await d.agentUp();
      const teamId = d.pane(lead).team.teamId;
      const reviewer = await d.memberUp(teamId, "reviewer");
      const deeper = await d.memberUp(teamId, "deep-reviewer");
      // Numbered with the built-in's holders: the address is one member,
      // whichever role of the pseudonym is on it.
      expect(d.pane(reviewer).team).toMatchObject({ role: "reviewer-1", roleId: null });
      expect(d.pane(deeper).team).toMatchObject({ role: "reviewer-2", roleId: "deep-reviewer" });
      const asLead = asAgent(d, lead);
      const asDeep = asAgent(d, deeper);
      const asReviewer = asAgent(d, reviewer);

      answered(await asLead("mail.send", { to: "reviewer-2", kind: "note", body: "Read it deeply." }));
      const note = expect.objectContaining({ kind: "note", body: "Read it deeply.", from: expect.objectContaining({ address: "lead" }) });
      // Briefed as the role on its seat, at its address.
      const briefing = expect.objectContaining({ kind: "team", body: expect.stringContaining('as "reviewer-2" — the Deep Reviewer') });
      expect(answered(await asDeep("mail.inbox", {}))).toMatchObject({ messages: expect.arrayContaining([note, briefing]) });
      expect(answered(await asReviewer("mail.inbox", {}))).not.toMatchObject({ messages: expect.arrayContaining([note]) });

      // Its own role's powers, never the built-in's its address spells.
      const made = answered(await asLead("task.create", { title: "Sort the queue" }));
      const id = text(made, "id");
      expect(answered(await asDeep("task.update", { id, priority: "high" }))).toMatchObject({ priority: "high", saved: true });
      refused(await asReviewer("task.update", { id, priority: "low" }));

      // Within one pseudonym a member keeps its address, and with it its
      // tasks and mail — even with a lower number free, which a newcomer
      // would take.
      await readyToReassign(d, reviewer);
      answered(await asLead("team.role", { agent: "reviewer-1", role: "impl" }));
      expect(d.pane(reviewer).team).toMatchObject({ role: "impl-1", roleId: null });
      await readyToReassign(d, deeper);
      const original = d.session(deeper);
      answered(await asLead("team.role", { agent: "reviewer-2", role: "reviewer" }));
      expect(d.pane(deeper).team).toMatchObject({ role: "reviewer-2", roleId: null });
      await readyToReassign(d, deeper, original);
      answered(await asLead("team.role", { agent: "reviewer-2", role: "deep-reviewer" }));
      expect(d.pane(deeper).team).toMatchObject({ role: "reviewer-2", roleId: "deep-reviewer" });
    });
  });

  it("team.suspend from an agent stops its team at once, itself included, and team.resume brings a member back in its conversation", async () => {
    const d = await open();
    const { project, lead, team, member, session, ask } = await ledUp(d);
    const { flow } = await uiOn(d);
    const down = (paneId: string) => d.phase(paneId) === "suspended" && d.settled() && d.slot(paneId) === "none";
    answered(await ask("agent.suspend", { project: project.id, agent: member }));
    await until("the member is suspended", () => down(member));
    expect(answered(await ask("team.resume", { project: project.id, team }))).toMatchObject({ members: [{ paneId: member, outcome: { kind: "resuming" } }] });
    await until("the member is back", () => d.slot(member) === "live" && d.launches(member).length === 2);
    expect(await d.upAndBound(member)).toBe(session);

    lastWord(d, lead, "team.suspend", { project: project.id, team });
    await until("the whole team is suspended", () => down(member) && down(lead));
    expect(flow().pause.confirming).toBeNull();
  });

  it("agent.stop parks in place and the next start resumes the recorded conversation", async () => {
    const d = await open();
    const { project, member: paneId, session, ask } = await ledUp(d);
    const target = { project: project.id, agent: paneId };
    answered(await ask("agent.stop", target));
    await until(`${paneId} stopped`, () => d.pane(paneId).idle?.reason === "parked" && d.settled() && d.slot(paneId) === "none");
    expect(d.phase(paneId)).not.toBe("suspended");
    expect(d.pane(paneId).session?.id).toBe(session);
    expect(refused(await ask("agent.stop", target))).toContain("cannot be stopped");
    expect(d.launches(paneId)).toHaveLength(1);
    answered(await ask("agent.resume", target));
    await until(`${paneId} back`, () => d.slot(paneId) === "live" && d.launches(paneId).length === 2);
    expect(await d.upAndBound(paneId)).toBe(session);
  });

  it("agent.restart resumes the addressed conversation unless fresh is explicit", async () => {
    const d = await open();
    const { project, member: paneId, session, ask } = await ledUp(d);
    const target = { project: project.id, agent: paneId };
    await d.restartReady(paneId);
    const selected = d.runtime.orchestrator.getView().paneActions[paneId]?.restart;
    expect(answered(await ask("agent.restart", target))).toEqual({ projectId: project.id, paneId });
    expect(d.intents()).toContainEqual({ kind: "restart", project: project.id, pane: paneId, mode: "resume", target: selected });
    await until("the resumed agent runs", () => d.slot(paneId) === "live" && d.launches(paneId).length === 2);
    expect(await d.upAndBound(paneId)).toBe(session);
    await d.restartReady(paneId);
    answered(await ask("agent.restart", { ...target, mode: "fresh" }));
    await until("the new session runs", () => d.slot(paneId) === "live" && d.launches(paneId).length === 3);
    expect(await d.upAndBound(paneId)).not.toBe(session);
    expect(d.launches(paneId)[2]?.args).not.toContain("--resume");
  });

  it("agent.suspend stops the agent and keeps its pane; agent.resume brings the same conversation back", async () => {
    const d = await open();
    const { project, member: paneId, session, ask } = await ledUp(d);
    answered(await ask("agent.suspend", { project: project.id, agent: paneId }));
    await until(`${paneId} suspended`, () => d.phase(paneId) === "suspended" && d.settled() && d.slot(paneId) === "none");
    expect(d.pane(paneId).session?.id).toBe(session);

    answered(await ask("agent.resume", { project: project.id, agent: paneId }));
    await until(`${paneId} back`, () => d.slot(paneId) === "live" && d.launches(paneId).length === 2);
    expect(await d.upAndBound(paneId)).toBe(session);

    expect(refused(await ask("agent.resume", { project: project.id, agent: paneId }))).toMatch(/is already running\.$/);
    expect(d.launches(paneId)).toHaveLength(2);
  });

  // The explicit worktree action is separate from the MCP team.create tool.
  async function newWorktree(d: Deck) {
    await savedBindings(d);
    const project = d.project();
    const folder = project.folders.find(({ path }) => path === host().work);
    if (!folder) throw new Error("the repository is missing");
    const { source, place } = await locationFor(project.id, null, folder.id);
    if (!source || !place) throw new Error("no place for a worktree");
    return { kind: "new", place, base: null, source } as const;
  }

  it("project.update changes the project on the deck, and the next team's worktree goes under the new base", async () => {
    const d = await open();
    d.gitRepo();
    const project = await d.projectUp();
    // Among the test's own folders: no other run has it, and it goes with them.
    const base = join(host().trees, "elsewhere");
    mkdirSync(base);
    await uiOn(d);
    const ask = await driver(d);
    const before = d.project();
    expect(refused(await ask("project.update", { project: project.id, name: "partial", mark: "ABC" }))).toContain("two characters");
    expect(d.project()).toMatchObject({ name: before.name, folders: before.folders });
    expect(refused(await ask("project.update", { project: project.id, name: "partial", cwd: "/ignored" }))).not.toBe("");
    expect(d.project()).toMatchObject({ name: before.name, folders: before.folders });
    const updated = answered(await ask("project.update", { project: project.id, name: "renamed", mark: "R", worktreeBaseDir: base }));
    expect(d.project().folders).toEqual(before.folders);
    expect(await d.runtime.orchestrator.updateProject(before, { name: "stale" })).toMatchObject({
      kind: "refused", refusal: { kind: "projectChanged" },
    });
    expect(updated).toMatchObject({ projectId: project.id, name: "renamed", mark: "R", worktreeBaseDir: base });
    expect(d.project()).toMatchObject({ name: "renamed", mark: "R", worktreeBaseDir: base });

    const site = await newWorktree(d);
    expect(site.place.path.startsWith(base + "/")).toBe(true);
    const team = await d.teamUp("next", site, project);
    await until("next is made under the new base", () => attachedAt(d, team) === site.place.path && d.settled());
    expect(existsSync(site.place.path)).toBe(true);

    expect(refused(await ask("project.update", { project: project.id }))).toContain("nothing to change");
    expect(refused(await ask("project.update", { project: "", name: "x" }))).not.toBe("");
    expect(d.project().name).toBe("renamed");
    // With none named it is the active project, not the caller's own.
    const others = () => d.runtime.deckStore.getSnapshot().projects
      .filter((other) => other.id !== project.id)
      .map(({ id, name, mark, worktreeBaseDir }) => ({ id, name, mark, worktreeBaseDir }));
    const untouched = others();
    expect(untouched).toMatchObject([{ name: "driver" }]);
    expect(d.runtime.deckStore.getSnapshot().activeId).toBe(project.id);
    expect(answered(await ask("project.update", { mark: "" }))).toMatchObject({ projectId: project.id, name: "renamed", mark: null, worktreeBaseDir: base });
    expect(d.project()).toMatchObject({ name: "renamed", worktreeBaseDir: base });
    expect(d.project().mark ?? null).toBeNull();
    expect(others()).toEqual(untouched);
  });

  it("team.retry retries a failed worktree create through the machine, and refuses a team with nothing to retry", async () => {
    const d = await open();
    d.gitRepo();
    const project = await d.projectUp();
    await uiOn(d);
    const site = await newWorktree(d);
    // A file at the configured base blocks parent creation before Git
    // can leave a branch or checkout behind.
    const base = host().trees;
    rmdirSync(base);
    writeFileSync(base, "", { flag: "wx" });
    let teamId: string;
    try {
      teamId = await d.teamUp("blocked", site, project);
      // The create failed, and the machine has let it go: the team's Retry
      // is open, as its menu reads it.
      await until("the create failed and Retry is open", () =>
        createFailed(teamNamed(d.project(), "blocked")?.location) && d.runtime.orchestrator.teamActs(project.id, teamId)?.gates?.retry === null);
    } finally {
      unlinkSync(base);
      mkdirSync(base);
    }
    // The person's: the team is not its maker's, and nobody on it runs yet.
    const retried = answered(await asPerson(d, "team.retry", { project: project.id, team: teamId }));
    const worktree = worktreeIn(retried);
    await until("the retry made it", () => attachedAt(d, teamId) === worktree.path);
    expect(existsSync(worktree.path)).toBe(true);
    expect(d.intents().map(({ kind }) => kind)).toContain("retry");

    expect(refused(await asPerson(d, "team.retry", { project: project.id, team: teamId }))).toContain("not waiting on a worktree create");
  });

  it("agent.close from the person opens their confirm, and the agent goes only once they confirm", async () => {
    const d = await open();
    const { project, lead, member } = await ledUp(d);
    const { flow } = await uiOn(d);
    // Drawn by the host, not counted: twelve digits, whatever is on the deck.
    for (const paneId of [lead, member]) expect(paneId).toMatch(/^pane-[1-9]\d{11}$/);
    const target = { project: project.id, agent: member };

    expect(answered(await asPerson(d, "agent.close", target))).toMatchObject({ paneId: member, confirm: "dialog" });
    await until("the confirm is open", () => flow().closing !== null);
    await act(async () => flow().cancelClose());
    expect(d.intents().some((intent) => intent.kind === "closeAgent")).toBe(false);
    expect(d.slot(member)).toBe("live");

    answered(await asPerson(d, "agent.close", target));
    await until("the confirm is open again", () => flow().closing !== null);
    await act(async () => flow().confirmClose());
    await until(`${member} has left the deck, its process ended`, () => !d.project().panes.some((pane) => pane.id === member) && d.slot(member) === "none");
    expect(d.slot(lead)).toBe("live");
  });

  it("agent.close from a lead closes its member at once, and the lead itself, whose team stays", async () => {
    const d = await open();
    const { project, lead, team, member, ask } = await ledUp(d);
    const { flow } = await uiOn(d);
    const gone = (paneId: string) => !d.project().panes.some((pane) => pane.id === paneId) && d.slot(paneId) === "none";

    expect(answered(await ask("agent.close", { project: project.id, agent: member }))).toMatchObject({ paneId: member, closing: true });
    await until("the member is gone", () => gone(member) && d.settled());
    expect(d.slot(lead)).toBe("live");
    lastWord(d, lead, "agent.close", { project: project.id, agent: lead });
    await until("the lead is gone", () => gone(lead) && d.settled());
    expect((d.project().teams ?? []).map(({ id }) => id)).toContain(team);
    expect(flow().closing).toBeNull();
  });

  it("refuses control to an agent without the power and to a lead of another team, and asks nothing of the machine", async () => {
    const d = await open();
    const { project, lead, team, member } = await ledUp(d);
    await uiOn(d);
    const flat = join(host().work, "flat");
    const other = join(host().work, "other");
    for (const folder of [flat, other]) mkdirSync(folder, { recursive: true });
    const peer = await d.addAgent({ role: "peer", site: { kind: "existing", cwd: flat } });
    await d.upAndBound(peer);
    await savedBindings(d);
    const stranger = await d.addAgent({ role: "lead", site: { kind: "existing", cwd: other } });
    await d.upAndBound(stranger);
    // One of each kind: every command that controls is asked in control.test.
    const controls = (agent: string, onTeam: string): [string, RawArgs][] => [
      ["agent.close", { project: project.id, agent }],
      ["pane.write", { project: project.id, agent, text: "hi" }],
      ["team.disband", { project: project.id, team: onTeam, deleteWorktree: true }],
    ];
    const starts: [string, RawArgs][] = [
      ["team.create", { project: project.id, directory: host().work, shared: true, agentType: STUB_AGENT, model: "cli-default", role: "peer" }],
      ["team.add", { project: project.id, team: d.pane(peer).team.teamId, agentType: STUB_AGENT, model: "cli-default", role: "peer" }],
    ];
    const mayNot = powerRefusalWords({ kind: "mayNot", power: "manageAgents" });
    const before = d.intents().length;
    // Each on its own team, so the power alone stands in the way.
    for (const [id, args] of controls(lead, team)) expect(refused(await asAgent(d, member)(id, args)), id).toBe(mayNot);
    for (const [id, args] of [...controls(peer, d.pane(peer).team.teamId), ...starts]) expect(refused(await asAgent(d, peer)(id, args)), id).toBe(mayNot);
    for (const [id, args] of controls(member, team)) expect(refused(await asAgent(d, stranger)(id, args)), id).toBe(controlRefusalWords({ kind: "otherTeam" }));
    expect(d.intents()).toHaveLength(before);
    for (const paneId of [lead, member, peer, stranger]) expect(d.slot(paneId)).toBe("live");
  });

  async function disbandScenario(d: Deck) {
    const project = await d.projectUp();
    const { flow } = await uiOn(d);
    const ask = await driver(d);
    const disband = async ({ team, lead }: { team: string; lead: string }, args: RawArgs) => {
      const mark = host().tape.length;
      lastWord(d, lead, "team.disband", { project: project.id, team, ...args });
      await until(`${team} is gone`, () => !(d.project().teams ?? []).some(({ id }) => id === team) && d.slot(lead) === "none");
      await until("the disband is over", () => d.over(mark));
      // What the command answered, whether or not its caller lived to hear.
      const journal = d.journal();
      expect(journal[journal.length - 1]).toMatchObject({ commandId: "team.disband", outcome: "ok" });
      expect(flow().closing).toBeNull();
    };

    return { project, ask, disband };
  }

  it("team.disband from its lead removes the clean worktree and branch only with deleteWorktree", async () => {
    const d = await open();
    d.gitRepo();
    const { project, disband } = await disbandScenario(d);
    const teamUp = async (name: string) => {
      const site = await newWorktree(d);
      const worktree = site.place;
      const team = await d.teamUp(name, site, project);
      await until(`${name} is made`, () => attachedAt(d, team) === worktree.path && d.settled());
      const lead = await d.memberUp(team, "lead");
      // Both checkouts are clean so only deleteWorktree decides their fate.
      return { team, lead, worktree };
    };
    const kept = await teamUp("kept");
    await disband(kept, {});
    expect(existsSync(kept.worktree.path)).toBe(true);
    expect(branches()).toContain(kept.worktree.branch);

    const gone = await teamUp("gone");
    await disband(gone, { deleteWorktree: true });
    expect(existsSync(gone.worktree.path)).toBe(false);
    expect(branches()).not.toContain(gone.worktree.branch);
    expect(existsSync(kept.worktree.path)).toBe(true);
  });

  it("team.disband leaves a plain directory intact and its closed session still requires Share", async () => {
    const d = await open();
    const { project, ask, disband } = await disbandScenario(d);
    // A plain directory stays. The first team's closed session still uses it.
    const plain = join(host().work, "plain");
    mkdirSync(plain);
    expect((await d.runtime.orchestrator.addFolder(project, plain)).kind).toBe("accepted");
    await until("it is a folder of the project", () => d.project().folders.some(({ path }) => path === plain) && d.settled());
    writeFileSync(join(plain, "unsaved.txt"), "not in git");
    const createPlain = (shareConfirmation?: string) => ask("team.create", {
      project: project.id, directory: plain, agentType: STUB_AGENT, model: "cli-default", role: "lead",
      ...(shareConfirmation && { shared: true, shareConfirmation }),
    });
    const settle = async (shareConfirmation?: string) => {
      const made = answered(await createPlain(shareConfirmation));
      const lead = text(made, "paneId");
      await d.upAndBound(lead);
      return { team: text(made, "teamId"), lead };
    };
    await disband(await settle(), { deleteWorktree: true });
    expect(existsSync(join(plain, "unsaved.txt"))).toBe(true);
    await savedBindings(d);
    const shown = refused(await createPlain());
    expect(shown).toContain(plain);
    await settle(confirmation(shown));
  });
});
