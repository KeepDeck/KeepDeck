import { createCommandRegistry } from "./commands/registry";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  initialDeckState,
  type Workspace,
} from "../domain/deck";
import { createWorkspaceInstance } from "../domain/workspaceInstance";
import type { IntentOutcome } from "../domain/lifecycle";
import type { Notification } from "../domain/notifications";
import { intentOutcomeText } from "../presentation/lifecycleWords";
import { createDeckStore } from "./deckStore";
import { deckQueue } from "./deckWrites.test-support";
import { createHintChannel } from "./hintChannel";
import {
  createApplicationController,
  type ApplicationOrchestrator,
  type ApplicationPlugins,
} from "./applicationController";
import type { PaneInputFocusPort } from "../presentation/paneInputFocusController";
import { shipped } from "../ipc/generated/roles/catalogExamples";
import type { Preview } from "../ipc/generated/lifecycle/Preview";
import type { RoleCommandPort } from "./coreCommands/roles";
import { fakeMcpLibrary } from "./mcpLibrary.fake";
import { fakeSkillsLibrary } from "./skillsLibrary.fake";
import { createStageActions, type StageActions, type StageOutcome } from "./stageActions";

const workspace = (): Workspace => ({
  id: "ws-1",
  instance: createWorkspaceInstance(),
  name: "Workspace",
  cwd: "/repo",
  worktreeBaseDir: null,
  teams: [{ id: "team-1", name: "Workspace", location: { kind: "attached", cwd: "/repo" } }],
  panes: [
    { id: "pane-1", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "lead" } },
    { id: "pane-2", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "impl-1" } },
  ],
});

function dependencies() {
  const plugins = {
    bootstrapPlugins: vi.fn<ApplicationPlugins["bootstrapPlugins"]>(async () => {}),
    revealPluginView: vi.fn<ApplicationPlugins["revealPluginView"]>(() => true),
  } satisfies ApplicationPlugins;
  const accepted: IntentOutcome = { kind: "accepted", op: 1, minted: { workspace: null, team: "team-1", panes: [] } };
  const orchestrator = {
    stop: vi.fn<ApplicationOrchestrator["stop"]>(),
    close: vi.fn<ApplicationOrchestrator["close"]>(async () => accepted),
    teamActs: vi.fn<ApplicationOrchestrator["teamActs"]>(() => null),
    suspendTeam: vi.fn<ApplicationOrchestrator["suspendTeam"]>(async () => []),
    restart: vi.fn<ApplicationOrchestrator["restart"]>(),
    suspend: vi.fn<ApplicationOrchestrator["suspend"]>(async () => ({ kind: "suspending" })),
    resume: vi.fn<ApplicationOrchestrator["resume"]>(async () => ({ kind: "resuming" })),
    resumeTeam: vi.fn<ApplicationOrchestrator["resumeTeam"]>(async () => []),
    restore: vi.fn<ApplicationOrchestrator["restore"]>(async () => accepted),
    createPane: vi.fn<ApplicationOrchestrator["createPane"]>(async () => accepted),
    createTeam: vi.fn<ApplicationOrchestrator["createTeam"]>(async () => accepted),
    retryProvisioning: vi.fn<ApplicationOrchestrator["retryProvisioning"]>(async () => accepted),
    createWorkspace: vi.fn<ApplicationOrchestrator["createWorkspace"]>(async () => accepted),
    reachOf: vi.fn<ApplicationOrchestrator["reachOf"]>(() => ({ kind: "running" })),
    updateWorkspace: vi.fn<ApplicationOrchestrator["updateWorkspace"]>(async () => ({ kind: "refused", refusal: { kind: "notFound" } })),
    startFresh: vi.fn<ApplicationOrchestrator["startFresh"]>(async () => accepted),
  } satisfies ApplicationOrchestrator;
  return { plugins, orchestrator };
}

function ui() {
  return {
    agents: vi.fn(() => []),
    requestCloseAgent: vi.fn(),
    requestSuspendTeam: vi.fn(() => false),
    requestDisbandTeam: vi.fn(),
    openSettings: vi.fn(() => true),
    openUsage: vi.fn(() => true),
    canOpenDialog: vi.fn(() => true),
    showReview: vi.fn(),
    canOpenTasks: vi.fn(() => true),
    openTasks: vi.fn(() => true),
    setCreating: vi.fn(),
    pushAlert: vi.fn(),
  };
}

function paneInputFocus(): PaneInputFocusPort {
  return { requestFocus: vi.fn() };
}

const DONE: StageOutcome = { kind: "done" };

/** The stage's writer as a conduit: every action written. */
function stage(): Pick<StageActions, "enterTeam" | "show" | "reveal" | "minimize"> {
  return {
    enterTeam: vi.fn(async () => DONE),
    show: vi.fn(async () => DONE),
    reveal: vi.fn(async () => DONE),
    minimize: vi.fn(async () => DONE),
  };
}

const disposals: (() => void)[] = [];
afterEach(() => {
  for (const dispose of disposals.splice(0)) dispose();
});

/** The real stage's writer over `deck`, through the deck's one queue of
 * writes and a test frame door, saying its faults in the real hint channel. */
function stageOver(deck: ReturnType<typeof createDeckStore>) {
  const queue = deckQueue(deck);
  const hints = createHintChannel();
  disposals.push(queue.dispose, hints.dispose);
  // No item of a team's shape is chosen here: its ask answers nothing.
  const arrangement = { ask: async () => ({ kind: "fault" as const, fault: { kind: "unreachable" as const, error: "not asked here" } }) };
  return { stage: createStageActions(queue.writes, hints, arrangement), door: queue.door, hints };
}

/** Past every promise and timer queued so far. */
const flush = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

/** These cases are about registration and lifetime, not about either library
 * — each is a conduit here, and the `skills.*` / `mcp.*` sets have their own
 * suites. */
const noSkills = fakeSkillsLibrary;
const noMcp = fakeMcpLibrary;
const noPreview = async (): Promise<Preview> => ({ refusal: null, stops: [], folders: [], creations: [], lastOf: null });
/** The role catalog, as a conduit too: the `roles.*` set has its own suite. */
const noRoles: RoleCommandPort = { catalog: () => shipped, create: async () => ({ kind: "asked", asked: { kind: "notSent" } }) };

describe("application controller", () => {
  it("owns command registration and plugin bootstrap for its lifetime", async () => {
    const deck = createDeckStore();
    const registry = createCommandRegistry();
    const { plugins, orchestrator } = dependencies();
    const controller = createApplicationController({
      deck,
      plugins,
      orchestrator,
      paneInputFocus: paneInputFocus(),
      stage: stage(),
      skills: noSkills(),
      mcpLibrary: noMcp(),
      registry,
      judgeSpawn: async () => null,
      judgeControl: async () => null,
      previewClose: noPreview,
      models: { ask: async () => ({ kind: "notOffered" }) },
      roles: noRoles,
      teamsIn: async () => [],
    });
    const view = ui();
    controller.bindUi(view);

    controller.start();
    controller.start();
    expect(plugins.bootstrapPlugins).toHaveBeenCalledOnce();
    expect(registry.has("settings.open")).toBe(true);
    await registry.execute(
      "settings.open",
      {},
      { kind: "plugin", pluginId: "keepdeck.example" },
    );
    expect(view.openSettings).toHaveBeenCalledWith(
      "plugin:keepdeck.example",
    );

    controller.dispose();
    expect(registry.has("settings.open")).toBe(false);
  });

  /** The core commands, registered by a controller over a deck whose
   * team-1 holds pane-1 maximized, pane-2 behind it and pane-3 minimized —
   * where the person's show and an agent's reveal part — and the real
   * stage's writer, its show and reveal watched. */
  function commandsUnderMaximize() {
    const target: Workspace = {
      ...workspace(),
      panes: [
        ...workspace().panes,
        { id: "pane-3", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "impl-2" } },
      ],
    };
    const deck = createDeckStore({
      ...initialDeckState,
      workspaces: [target],
      activeId: "ws-1",
      viewByWs: { "ws-1": { teamOpen: "team-1", select: "pane-1", focus: ["pane-1"], minimized: ["pane-3"] } },
    });
    const registry = createCommandRegistry();
    const { plugins, orchestrator } = dependencies();
    const focus = paneInputFocus();
    const { stage } = stageOver(deck);
    const show = vi.spyOn(stage, "show");
    const reveal = vi.spyOn(stage, "reveal");
    const controller = createApplicationController({
      deck,
      plugins,
      orchestrator,
      paneInputFocus: focus,
      stage,
      skills: noSkills(),
      mcpLibrary: noMcp(),
      registry,
      judgeSpawn: async () => null,
      judgeControl: async () => null,
      previewClose: noPreview,
      models: { ask: async () => ({ kind: "notOffered" }) },
      roles: noRoles,
      teamsIn: async () => [],
    });
    const view = ui();
    controller.bindUi(view);
    controller.start();
    disposals.push(() => controller.dispose());
    return { deck, registry, focus, show, reveal, view };
  }

  it("shows a pane the person addresses through a plugin — the voice — as a tray chip does: into the maximize up on its grid, on loan to it, then selected and given the keyboard", async () => {
    const { deck, registry, focus, show, reveal } = commandsUnderMaximize();

    const result = await registry.execute("agent.focus", { agent: "pane-3" }, { kind: "plugin", pluginId: "keepdeck.voice" });

    expect(result).toEqual({ ok: true, value: { workspaceId: "ws-1", paneId: "pane-3" } });
    await vi.waitFor(() => expect(focus.requestFocus).toHaveBeenCalledWith("pane-3", { workspaceId: "ws-1" }));
    // Minimized still: the maximize ending puts it back on the shelf.
    expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({
      teamOpen: "team-1",
      select: "pane-3",
      focus: ["pane-3"],
      minimized: ["pane-3"],
    });
    expect(show).toHaveBeenCalledWith("ws-1", "pane-3");
    expect(reveal).not.toHaveBeenCalled();
  });

  it("reveals a pane an agent addresses from its pane, as an agent's tool always has: the maximize comes down, then selected and given the keyboard, the form of a new workspace closed", async () => {
    const { deck, registry, focus, show, reveal, view } = commandsUnderMaximize();

    const result = await registry.execute(
      "agent.focus",
      { agent: "pane-3" },
      { kind: "external", client: "mcp", pane: { id: "pane-1", workspaceId: "ws-1", label: "Claude" } },
    );

    expect(result).toEqual({ ok: true, value: { workspaceId: "ws-1", paneId: "pane-3" } });
    await vi.waitFor(() => expect(focus.requestFocus).toHaveBeenCalledWith("pane-3"));
    expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-3" });
    expect(view.setCreating).toHaveBeenCalledExactlyOnceWith(false);
    expect(reveal).toHaveBeenCalledWith("ws-1", "pane-3");
    expect(show).not.toHaveBeenCalled();
  });

  describe("View ▸ Minimize Agent", () => {
    /** A controller over ws-1 — its team-1 open, pane-1 and pane-2 on it,
     * the view `view` — and the real stage's writer, its minimize watched. */
    function minimizing(view: { select?: string; minimized?: string[] }) {
      const deck = createDeckStore({
        ...initialDeckState,
        workspaces: [workspace()],
        activeId: "ws-1",
        viewByWs: { "ws-1": { teamOpen: "team-1", ...view } },
      });
      const { plugins, orchestrator } = dependencies();
      const { stage, hints } = stageOver(deck);
      const minimize = vi.spyOn(stage, "minimize");
      const controller = createApplicationController({
        deck,
        plugins,
        orchestrator,
        paneInputFocus: paneInputFocus(),
        stage,
        skills: noSkills(),
        mcpLibrary: noMcp(),
        registry: createCommandRegistry(),
        judgeSpawn: async () => null,
        judgeControl: async () => null,
        previewClose: noPreview,
        models: { ask: async () => ({ kind: "notOffered" }) },
        roles: noRoles,
        teamsIn: async () => [],
      });
      controller.bindUi(ui());
      disposals.push(() => controller.dispose());
      return { deck, controller, minimize, hints };
    }

    it("minimizes the agent the chords act on — the selected one — through the stage's one door", async () => {
      const { deck, controller, minimize, hints } = minimizing({ select: "pane-2" });

      controller.minimizeAgent();

      expect(minimize).toHaveBeenCalledExactlyOnceWith("ws-1", "pane-2");
      await vi.waitFor(() => expect(deck.getSnapshot().viewByWs["ws-1"]?.minimized).toEqual(["pane-2"]));
      expect(hints.current()).toBeNull();
    });

    it("refuses the last agent on its grid, as the door does: nothing written, the refusal said in the hint channel", async () => {
      const { deck, controller, minimize, hints } = minimizing({ select: "pane-2", minimized: ["pane-1"] });
      const view = deck.getSnapshot().viewByWs["ws-1"];

      controller.minimizeAgent();

      expect(minimize).toHaveBeenCalledExactlyOnceWith("ws-1", "pane-2");
      await vi.waitFor(() => expect(hints.current()).toEqual({ kind: "minimizeRefused", refusal: { kind: "lastVisible" } }));
      expect(deck.getSnapshot().viewByWs["ws-1"]).toBe(view);
    });

    it("asks nothing with no agent the chords act on: several on the grid, none selected", async () => {
      const { deck, controller, minimize, hints } = minimizing({});
      const view = deck.getSnapshot().viewByWs["ws-1"];

      controller.minimizeAgent();
      await flush();

      expect(minimize).not.toHaveBeenCalled();
      expect(deck.getSnapshot().viewByWs["ws-1"]).toBe(view);
      expect(hints.current()).toBeNull();
    });
  });

  it("shows the pane a notification is about, in one ordered policy operation", async () => {
    const target = workspace();
    const deck = createDeckStore({
      ...initialDeckState,
      workspaces: [target],
      activeId: "ws-1",
      viewByWs: {
        "ws-1": {
          select: "pane-1",
          minimized: ["pane-2"],
          suspendedTray: ["pane-2"],
        },
      },
    });
    const { plugins, orchestrator } = dependencies();
    const focus = paneInputFocus();
    const { stage } = stageOver(deck);
    const show = vi.spyOn(stage, "show");
    const reveal = vi.spyOn(stage, "reveal");
    const controller = createApplicationController({
      deck,
      plugins,
      orchestrator,
      paneInputFocus: focus,
      stage,
      skills: noSkills(),
      mcpLibrary: noMcp(),
      registry: createCommandRegistry(),
      judgeSpawn: async () => null,
      judgeControl: async () => null,
      previewClose: noPreview,
      models: { ask: async () => ({ kind: "notOffered" }) },
      roles: noRoles,
      teamsIn: async () => [],
    });
    const view = ui();
    controller.bindUi(view);
    const notification: Notification = {
      id: "n-1",
      title: "A pane",
      severity: "info",
      at: 0,
      source: {
        type: "pane",
        workspace: { id: target.id, instance: target.instance },
        paneId: "pane-2",
      },
    };

    controller.openNotification(notification);
    expect(show).toHaveBeenCalledWith("ws-1", "pane-2");
    expect(reveal).not.toHaveBeenCalled();
    await vi.waitFor(() => expect(focus.requestFocus).toHaveBeenCalledWith("pane-2", { workspaceId: "ws-1" }));
    expect(view.setCreating).toHaveBeenCalledWith(false);

    // The pane is on a team: reaching it opens that team's grid.
    expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({
      select: "pane-2",
      teamOpen: "team-1",
    });
  });

  it("goes no further than the stage wrote: a team or a show it kept back neither brings the workspace forward nor selects and focuses the pane, and the form of a new workspace stays", async () => {
    const target = workspace();
    const other: Workspace = { ...workspace(), id: "ws-2", instance: createWorkspaceInstance(), panes: [] };
    const deck = createDeckStore({
      ...initialDeckState,
      workspaces: [other, target],
      activeId: "ws-2",
      viewByWs: { "ws-1": { select: "pane-1", minimized: ["pane-2"] } },
    });
    const { plugins, orchestrator } = dependencies();
    const focus = paneInputFocus();
    const { stage, door } = stageOver(deck);
    const controller = createApplicationController({
      deck,
      plugins,
      orchestrator,
      paneInputFocus: focus,
      stage,
      skills: noSkills(),
      mcpLibrary: noMcp(),
      registry: createCommandRegistry(),
      judgeSpawn: async () => null,
      judgeControl: async () => null,
      previewClose: noPreview,
      models: { ask: async () => ({ kind: "notOffered" }) },
      roles: noRoles,
      teamsIn: async () => [],
    });
    const view = ui();
    controller.bindUi(view);
    await flush();

    door.fail({ kind: "unreachable" });
    controller.activateTeam("ws-1", "team-1");
    await flush();
    expect(deck.getSnapshot().activeId).toBe("ws-2");
    expect(deck.getSnapshot().viewByWs["ws-1"]?.teamOpen).toBeUndefined();

    door.fail({ kind: "unreachable" });
    controller.showPane("ws-1", "pane-2");
    await flush();
    // The pane, kept hidden, neither brings its workspace forward nor is
    // selected and given the keyboard.
    expect(deck.getSnapshot().activeId).toBe("ws-2");
    expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({ select: "pane-1", minimized: ["pane-2"] });
    expect(focus.requestFocus).not.toHaveBeenCalled();
    expect(view.setCreating).not.toHaveBeenCalled();
  });

  /** A controller over ws-1 (pane-1, pane-2 on team-1) behind ws-2, on
   * screen; the real stage's writer, its show and reveal watched; the
   * machine's answer to a Start fresh `answered`. */
  function startingFresh(answered: Promise<IntentOutcome>, activityOf?: Parameters<typeof createApplicationController>[0]["activityOf"]) {
    const target = workspace();
    const other: Workspace = { ...workspace(), id: "ws-2", instance: createWorkspaceInstance(), panes: [] };
    const deck = createDeckStore({ ...initialDeckState, workspaces: [other, target], activeId: "ws-2" });
    const { plugins, orchestrator } = dependencies();
    orchestrator.startFresh.mockReturnValue(answered);
    const focus = paneInputFocus();
    const { stage: writer } = stageOver(deck);
    vi.spyOn(writer, "show");
    vi.spyOn(writer, "reveal");
    const controller = createApplicationController({
      deck,
      plugins,
      orchestrator,
      paneInputFocus: focus,
      activityOf,
      stage: writer,
      skills: noSkills(),
      mcpLibrary: noMcp(),
      registry: createCommandRegistry(),
      judgeSpawn: async () => null,
      judgeControl: async () => null,
      previewClose: noPreview,
      models: { ask: async () => ({ kind: "notOffered" }) },
      roles: noRoles,
      teamsIn: async () => [],
    });
    controller.bindUi(ui());
    return { deck, orchestrator, focus, writer, controller, plugins, target };
  }

  it("rechecks the terminal prompt before typing a task number even during startup", async () => {
    const { orchestrator, controller } = startingFresh(
      Promise.resolve({ kind: "accepted", op: 1, minted: { workspace: null, team: null, panes: [] } }),
      () => ({ state: "waiting", reason: "permission", since: 1 }),
    );
    for (const kind of ["starting", "running", "restarting"] as const) {
      orchestrator.reachOf.mockReturnValue({ kind });
      expect(await controller.typeInto("pane-1", "task-7 ")).toBe("blocked");
    }
  });

  it("asks the manager to reveal a notification before any workspace change", () => {
    const { deck, plugins, controller, target } = startingFresh(Promise.resolve({ kind: "accepted", op: 1, minted: { workspace: null, team: null, panes: [] } }));
    const address = { id: target.id, instance: target.instance };
    plugins.revealPluginView.mockReturnValue(false);
    const open = (workspace = address) => controller.openNotification({
      id: "n", severity: "info", title: "Changes", at: 0,
      source: { type: "plugin", pluginId: "keepdeck.git", viewId: "changes", workspace },
    });
    open({ ...address, instance: createWorkspaceInstance() });
    expect(plugins.revealPluginView).not.toHaveBeenCalled();
    open();
    expect(plugins.revealPluginView).toHaveBeenCalledExactlyOnceWith(address, "keepdeck.git", "changes");
    expect(deck.getSnapshot().activeId).toBe("ws-2");
    expect(deck.getSnapshot().viewByWs).toEqual({});
    controller.dispose();
  });

  it("starts a pane afresh, and shows it to the person once the machine took it onto the root's team", async () => {
    let answer: (outcome: IntentOutcome) => void = () => {};
    const { deck, orchestrator, focus, writer, controller } = startingFresh(
      new Promise((resolve) => {
        answer = resolve;
      }),
    );

    controller.startFresh("ws-1", "pane-2", "reviewer");
    await flush();
    expect(orchestrator.startFresh).toHaveBeenCalledExactlyOnceWith("ws-1", "pane-2", "reviewer");
    // The machine answers once the pane is on the root's team: no show
    // before it.
    expect(writer.show).not.toHaveBeenCalled();

    answer({ kind: "accepted", op: 2, minted: { workspace: null, team: null, panes: [] } });
    await vi.waitFor(() => expect(focus.requestFocus).toHaveBeenCalledWith("pane-2", { workspaceId: "ws-1" }));
    expect(writer.show).toHaveBeenCalledExactlyOnceWith("ws-1", "pane-2");
    expect(writer.reveal).not.toHaveBeenCalled();
    expect(deck.getSnapshot().activeId).toBe("ws-1");
    expect(deck.getSnapshot().viewByWs["ws-1"]?.select).toBe("pane-2");
  });

  it.each<[string, IntentOutcome]>([
    ["refused", { kind: "refused", refusal: { kind: "barrierUp" } }],
    ["unanswered", { kind: "unanswered", reply: { kind: "unavailable" } }],
  ])("shows nothing of a Start fresh the machine did not take: %s", async (_, outcome) => {
    const { deck, focus, writer, controller } = startingFresh(Promise.resolve(outcome));
    const before = deck.getSnapshot();

    controller.startFresh("ws-1", "pane-2");
    await flush();

    expect(writer.show).not.toHaveBeenCalled();
    expect(writer.reveal).not.toHaveBeenCalled();
    expect(focus.requestFocus).not.toHaveBeenCalled();
    expect(deck.getSnapshot()).toBe(before);
  });

  it("routes a tasks notification to its workspace and opens the dialog on the task — silently when the workspace is gone", () => {
    const target = workspace();
    const other: Workspace = { ...workspace(), id: "ws-2", instance: createWorkspaceInstance(), panes: [] };
    const deck = createDeckStore({
      ...initialDeckState,
      workspaces: [other, target],
      activeId: "ws-2",
    });
    const { plugins, orchestrator } = dependencies();
    const controller = createApplicationController({
      deck,
      plugins,
      orchestrator,
      paneInputFocus: paneInputFocus(),
      stage: stage(),
      skills: noSkills(),
      mcpLibrary: noMcp(),
      registry: createCommandRegistry(),
      judgeSpawn: async () => null,
      judgeControl: async () => null,
      previewClose: noPreview,
      models: { ask: async () => ({ kind: "notOffered" }) },
      roles: noRoles,
      teamsIn: async () => [],
    });
    const view = ui();
    controller.bindUi(view);

    // The workspace comes on screen before its task is opened.
    const onScreen: (string | null)[] = [];
    view.openTasks.mockImplementation(() => {
      onScreen.push(deck.getSnapshot().activeId);
      return true;
    });

    controller.openNotification({
      id: "n-1",
      title: "A task",
      severity: "info",
      at: 0,
      source: {
        type: "tasks",
        workspace: { id: target.id, instance: target.instance },
        taskId: "task-7",
      },
    });
    expect(deck.getSnapshot().activeId).toBe("ws-1");
    // Whoever comes from a notification wants that task, not the list.
    expect(view.openTasks).toHaveBeenCalledWith({ workspaceId: "ws-1", taskId: "task-7", expanded: true }, { from: "ws-2", to: "ws-1" });
    expect(onScreen).toEqual(["ws-1"]);

    // The same id, another lifetime: the workspace this spoke of is gone.
    controller.openNotification({
      id: "n-2",
      title: "A task",
      severity: "info",
      at: 0,
      source: {
        type: "tasks",
        workspace: { id: target.id, instance: createWorkspaceInstance() },
        taskId: "task-7",
      },
    });
    expect(view.openTasks).toHaveBeenCalledTimes(1);

    // The door every other way in takes — a pane's chip — is the same one.
    deck.dispatch({ type: "selectWorkspace", id: "ws-2" });
    controller.openTask("ws-1", "task-8");
    expect(view.openTasks).toHaveBeenLastCalledWith({ workspaceId: "ws-1", taskId: "task-8" }, { from: "ws-2", to: "ws-1" });
    expect(onScreen).toEqual(["ws-1", "ws-1"]);

    // One that names no task: the board, as it opens by itself.
    controller.openNotification({
      id: "n-4",
      title: "Tasks",
      severity: "info",
      at: 0,
      source: { type: "tasks", workspace: { id: target.id, instance: target.instance }, taskId: null },
    });
    expect(view.openTasks).toHaveBeenLastCalledWith(null, { from: "ws-1", to: "ws-1" });
    view.openTasks.mockClear();

    // Another dialog is up, and Tasks cannot come: the person is not moved.
    deck.dispatch({ type: "selectWorkspace", id: "ws-2" });
    view.canOpenTasks.mockReturnValue(false);
    controller.openTask("ws-1", "task-9");
    expect(deck.getSnapshot().activeId).toBe("ws-2");
    expect(view.openTasks).not.toHaveBeenCalled();
    view.canOpenTasks.mockReturnValue(true);

  });

  it("routes a stats notification to its tab, and a digest's to the week it reports", () => {
    const deck = createDeckStore({ ...initialDeckState, workspaces: [workspace()], activeId: "ws-1" });
    const { plugins, orchestrator } = dependencies();
    const controller = createApplicationController({
      deck,
      plugins,
      orchestrator,
      paneInputFocus: paneInputFocus(),
      stage: stage(),
      skills: noSkills(),
      mcpLibrary: noMcp(),
      registry: createCommandRegistry(),
      judgeSpawn: async () => null,
      judgeControl: async () => null,
      previewClose: noPreview,
      models: { ask: async () => ({ kind: "notOffered" }) },
      roles: noRoles,
      teamsIn: async () => [],
    });
    const view = ui();
    controller.bindUi(view);
    controller.openNotification({ id: "n-1", title: "Badge", severity: "info", at: 0, source: { type: "stats", tab: "achievements" } });
    expect(view.openUsage).toHaveBeenLastCalledWith("achievements", undefined);
    controller.openNotification({ id: "n-2", title: "Week", severity: "info", at: 0, source: { type: "stats", tab: "weekly", week: 1_000 } });
    expect(view.openUsage).toHaveBeenLastCalledWith("weekly", 1_000);
  });

  it("goes nowhere for a notification behind a dialog that would hide it, and says so", () => {
    const target = workspace();
    const deck = createDeckStore({ ...initialDeckState, workspaces: [target], activeId: "ws-1" });
    const { plugins, orchestrator } = dependencies();
    const controller = createApplicationController({
      deck,
      plugins,
      orchestrator,
      paneInputFocus: paneInputFocus(),
      stage: stage(),
      skills: noSkills(),
      mcpLibrary: noMcp(),
      registry: createCommandRegistry(),
      judgeSpawn: async () => null,
      judgeControl: async () => null,
      previewClose: noPreview,
      models: { ask: async () => ({ kind: "notOffered" }) },
      roles: noRoles,
      teamsIn: async () => [],
    });
    const stats: Notification = { id: "n-1", title: "Badge", severity: "info", at: 0, source: { type: "stats", tab: "achievements" } };
    const task: Notification = { id: "n-2", title: "A task", severity: "info", at: 0, source: { type: "tasks", workspace: { id: target.id, instance: target.instance }, taskId: "task-7" } };
    // No page to open anything on yet.
    expect(controller.openNotification(stats)).toBe(false);

    const view = ui();
    controller.bindUi(view);
    expect([controller.openNotification(stats), controller.openNotification(task)]).toEqual([true, true]);
    expect([view.openUsage.mock.calls.length, view.openTasks.mock.calls.length]).toEqual([1, 1]);

    // Tasks itself is up: a task goes on in it, the rest would be hidden by it.
    view.canOpenDialog.mockReturnValue(false);
    expect([controller.openNotification(stats), controller.openNotification(task)]).toEqual([false, true]);
    view.canOpenTasks.mockReturnValue(false);
    expect(controller.openNotification(task)).toBe(false);
    expect([view.openUsage.mock.calls.length, view.openTasks.mock.calls.length]).toEqual([1, 2]);
    // The browser is over every dialog. (This one's workspace is gone: no door is asked.)
    expect(controller.openNotification({ id: "n-3", title: "A page", severity: "info", at: 0, source: { type: "artifacts", workspace: { id: target.id, instance: createWorkspaceInstance() }, artifactId: "page" } })).toBe(true);
  });

  it("puts a chosen workspace on screen and closes the form of a new workspace, as a pane shown in it does", () => {
    const other: Workspace = { ...workspace(), id: "ws-2", instance: createWorkspaceInstance(), panes: [] };
    const deck = createDeckStore({ ...initialDeckState, workspaces: [workspace(), other], activeId: "ws-1" });
    const { plugins, orchestrator } = dependencies();
    const controller = createApplicationController({
      deck,
      plugins,
      orchestrator,
      paneInputFocus: paneInputFocus(),
      stage: stage(),
      skills: noSkills(),
      mcpLibrary: noMcp(),
      registry: createCommandRegistry(),
      judgeSpawn: async () => null,
      judgeControl: async () => null,
      previewClose: noPreview,
      models: { ask: async () => ({ kind: "notOffered" }) },
      roles: noRoles,
      teamsIn: async () => [],
    });
    const view = ui();
    controller.bindUi(view);

    controller.selectWorkspace("ws-2");

    expect(deck.getSnapshot().activeId).toBe("ws-2");
    expect(view.setCreating).toHaveBeenCalledExactlyOnceWith(false);
  });

  it("asks for the workspace and closes the form, and says the machine's refusal", async () => {
    const deck = createDeckStore();
    const { plugins, orchestrator } = dependencies();
    const controller = createApplicationController({
      deck,
      plugins,
      orchestrator,
      paneInputFocus: paneInputFocus(),
      stage: stage(),
      skills: noSkills(),
      mcpLibrary: noMcp(),
      registry: createCommandRegistry(),
      judgeSpawn: async () => null,
      judgeControl: async () => null,
      previewClose: noPreview,
      models: { ask: async () => ({ kind: "notOffered" }) },
      roles: noRoles,
      teamsIn: async () => [],
    });
    const view = ui();
    controller.bindUi(view);

    controller.createWorkspace({ name: "Workspace", cwd: "/repo", worktreeBaseDir: null });
    await Promise.resolve();

    expect(orchestrator.createWorkspace).toHaveBeenCalledWith({ name: "Workspace", cwd: "/repo", worktreeBaseDir: null });
    expect(view.setCreating).toHaveBeenCalledWith(false);
    expect(view.pushAlert).not.toHaveBeenCalled();

    // The machine's refusal is said, in its words.
    const barred: IntentOutcome = { kind: "refused", refusal: { kind: "barrierUp" } };
    orchestrator.createWorkspace.mockResolvedValueOnce(barred);
    controller.createWorkspace({ name: "Other", cwd: "/other", worktreeBaseDir: null });
    await vi.waitFor(() => expect(view.pushAlert).toHaveBeenCalledWith("Couldn't create the workspace", intentOutcomeText(barred)));
  });

  it("retries a team's worktree and says the machine's refusal, never drops it", async () => {
    const deck = createDeckStore();
    const { plugins, orchestrator } = dependencies();
    const controller = createApplicationController({
      deck,
      plugins,
      orchestrator,
      paneInputFocus: paneInputFocus(),
      stage: stage(),
      skills: noSkills(),
      mcpLibrary: noMcp(),
      registry: createCommandRegistry(),
      judgeSpawn: async () => null,
      judgeControl: async () => null,
      previewClose: noPreview,
      models: { ask: async () => ({ kind: "notOffered" }) },
      roles: noRoles,
      teamsIn: async () => [],
    });
    const view = ui();
    controller.bindUi(view);

    controller.retryProvisioning("ws-1", "team-1");
    await Promise.resolve();
    expect(orchestrator.retryProvisioning).toHaveBeenCalledWith("ws-1", "team-1");
    expect(view.pushAlert).not.toHaveBeenCalled();

    const leaving: IntentOutcome = { kind: "refused", refusal: { kind: "targetLeaving" } };
    orchestrator.retryProvisioning.mockResolvedValueOnce(leaving);
    controller.retryProvisioning("ws-1", "team-1");
    await vi.waitFor(() => expect(view.pushAlert).toHaveBeenCalledWith("Couldn't retry the worktree", intentOutcomeText(leaving)));
  });

  it("asks a team back and names every member that is not coming, and why", async () => {
    const deck = createDeckStore({ ...initialDeckState, workspaces: [workspace()] });
    const { plugins, orchestrator } = dependencies();
    const controller = createApplicationController({
      deck,
      plugins,
      orchestrator,
      paneInputFocus: paneInputFocus(),
      stage: stage(),
      skills: noSkills(),
      mcpLibrary: noMcp(),
      registry: createCommandRegistry(),
      judgeSpawn: async () => null,
      judgeControl: async () => null,
      previewClose: noPreview,
      models: { ask: async () => ({ kind: "notOffered" }) },
      roles: noRoles,
      teamsIn: async () => [],
    });
    const view = ui();
    controller.bindUi(view);

    orchestrator.resumeTeam.mockResolvedValueOnce([
      { paneId: "pane-1", outcome: { kind: "resuming" } },
      { paneId: "pane-2", outcome: { kind: "refused", refusal: { kind: "alreadyClosing" } } },
    ]);
    controller.resumeTeam("ws-1", "team-1");
    await vi.waitFor(() => expect(view.pushAlert).toHaveBeenCalledTimes(1));
    expect(orchestrator.resumeTeam).toHaveBeenCalledWith("ws-1", "team-1");
    const [title, message] = view.pushAlert.mock.calls[0];
    expect(title).toBe("Can't resume the team");
    expect(message).toBe("claude 2 — It is already being closed.");

    // Everyone coming: nothing to say.
    view.pushAlert.mockClear();
    orchestrator.resumeTeam.mockResolvedValueOnce([{ paneId: "pane-1", outcome: { kind: "resuming" } }]);
    controller.resumeTeam("ws-1", "team-1");
    await Promise.resolve();
    await Promise.resolve();
    expect(view.pushAlert).not.toHaveBeenCalled();
  });

  it("restores a workspace by its live instance and says the machine's refusal", async () => {
    const ws = workspace();
    const deck = createDeckStore({ ...initialDeckState, workspaces: [ws] });
    const { plugins, orchestrator } = dependencies();
    const controller = createApplicationController({
      deck,
      plugins,
      orchestrator,
      paneInputFocus: paneInputFocus(),
      stage: stage(),
      skills: noSkills(),
      mcpLibrary: noMcp(),
      registry: createCommandRegistry(),
      judgeSpawn: async () => null,
      judgeControl: async () => null,
      previewClose: noPreview,
      models: { ask: async () => ({ kind: "notOffered" }) },
      roles: noRoles,
      teamsIn: async () => [],
    });
    const view = ui();
    controller.bindUi(view);

    const busy: IntentOutcome = { kind: "refused", refusal: { kind: "busy" } };
    orchestrator.restore.mockResolvedValueOnce(busy);
    controller.restoreWorkspace("ws-1");
    expect(orchestrator.restore).toHaveBeenCalledWith({ id: "ws-1", instance: ws.instance });
    await vi.waitFor(() => expect(view.pushAlert).toHaveBeenCalledWith("Couldn't restore the workspace", intentOutcomeText(busy)));

    controller.restoreWorkspace("ws-gone");
    expect(orchestrator.restore).toHaveBeenCalledTimes(1);
  });
});
