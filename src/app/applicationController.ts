import type { ReviewDestination } from "./reviewNotices";
import { reviewTitle, reviewUnavailable } from "../presentation/reviewNoticeWords";
import type { AgentInfo } from "../domain/agents";
import type { CommandRegistry } from "../domain/commands";
import { findWorkspace, tellInputBlock, type SpawnConfig } from "../domain/deck";
import type { IntentOutcome } from "../domain/lifecycle";
import type { Notification } from "../domain/notifications";
import type { PaneActivity } from "../domain/status";
import type { StatsTab } from "../domain/usage/statsTabs";
import { commands } from "./commandRegistry";
import type { CoreCommandDeps } from "./coreCommands";
import { registerCoreCommands } from "./systemCommands";
import { createDeckActions } from "./deckActions";
import { readDeck } from "./deckSurface";
import type { DeckStore } from "./deckStore";
import type { createPluginManager } from "./pluginManager";
import type { McpLibrary } from "./mcpLibrary";
import type { SkillsLibrary } from "./skillsLibrary";
import { openArtifactFromNotification } from "./artifacts/entryPoints";
import {
  settingsSectionForNotification,
  followPluginNotification,
  workspaceForNotification,
} from "./notificationNavigation";
import type { AgentOrchestrator } from "./agentOrchestrator";
import type { PaneInputFocusPort } from "../presentation/paneInputFocusController";
import { createPaneActivation } from "../presentation/paneViewActions";
import { paneHotkeyTarget } from "../presentation/stage/hotkeyTargets";
import { intentOutcomeText } from "../presentation/lifecycleWords";
import type { TaskFocus } from "../presentation/tasks/dialogState";
import type { Arrival } from "./useModalRouter";
import { askForTeamBack } from "./resumeOutcome";
import type { StageActions } from "./stageActions";
import { typeIntoPane, type PaneTook } from "./typeIntoPane";

/** The plugin side the controller drives: the one bootstrap at start, and
 * a plugin's view revealed for its notification. */
export type ApplicationPlugins = Pick<
  ReturnType<typeof createPluginManager>,
  "bootstrapPlugins" | "revealPluginView"
>;
/** The landings the controller and its commands go through. */
export type ApplicationOrchestrator = Pick<
  AgentOrchestrator,
  | "stop"
  | "close"
  | "teamActs"
  | "suspendTeam"
  | "restart"
  | "suspend"
  | "resume"
  | "resumeTeam"
  | "createPane"
  | "createTeam"
  | "retryProvisioning"
  | "createWorkspace"
  | "restore"
  | "reachOf"
  | "updateWorkspace"
  | "startFresh"
>;

export interface ApplicationUi {
  agents(): AgentInfo[];
  requestCloseAgent(wsId: string, paneId: string, label: string): void;
  /** Open the disband-confirm flow for a team — the card's Disband. */
  requestDisbandTeam(wsId: string, teamId: string): void;
  requestSuspendTeam(wsId: string, teamId: string): boolean;
  openSettings(sectionId: string | null): boolean;
  /** Statistics, on a tab when one is named — and Weekly on a week. */
  openUsage(tab: StatsTab | null, week?: number): boolean;
  /** Whether a dialog can come up now: none stands over the deck. */
  canOpenDialog(): boolean;
  showReview(review: ReviewDestination): void;
  /** Whether the Tasks dialog can come up now: nothing else stands over
   * the deck. */
  canOpenTasks(): boolean;
  /** Open the Tasks dialog, on a task when one is named, saying which
   * workspace it takes the person from. */
  openTasks(focus: TaskFocus | null, arrival: Arrival): boolean;
  setCreating(creating: boolean): void;
  pushAlert(title: string, message: string): void;
}

export interface ApplicationController {
  start(): void;
  bindUi(ui: ApplicationUi): () => void;
  selectWorkspace(id: string): void;
  /** Put the person inside a team: its workspace on screen, the team open
   * on the stage. One named operation rather than two calls from a view —
   * the `showPane` precedent — because the order is policy, not
   * rendering. The workspace comes forward once the team is open; a team
   * the stage did not open brings nothing forward. */
  activateTeam(wsId: string, teamId: string): void;
  /** Show one agent to the person, on every path a person takes to it — a
   * tray chip, a notification, needs-you, statistics, the voice: the pane
   * shown on its stage, then its workspace on screen and the pane selected
   * and taking the keyboard — once the show is written; a show the stage
   * did not write goes no further. */
  showPane(wsId: string, paneId: string): void;
  /** Type `text` into a pane's input line as if by hand, Enter not
   * pressed: whether its terminal took it. */
  typeInto(paneId: string, text: string): Promise<PaneTook>;
  /** Open one task to the person, on every path that names one — a
   * notification, a pane's chip: its workspace on screen, then Tasks open on
   * the task, or on the board when none is named. `expanded`: the task alone,
   * for a door whose person wants that task and not the list. While the app
   * offers no board the person stays where they are and is shown the switch. */
  openTask(wsId: string, taskId: string | null, expanded?: true): void;
  /** View ▸ Minimize Agent: the agent the chords act on
   * (`paneHotkeyTarget`) minimized through the stage's one door, which says
   * its own refusal in the hint channel. Nothing with no agent to act on. */
  minimizeAgent(): void;
  /** Start a pane whose team's folder is gone afresh on the workspace's
   * root team, and show it to the person once the machine took it there.
   * A refusal shows nothing: the pane's card already says why. */
  startFresh(wsId: string, paneId: string, role?: string): void;
  /** Go to what `notification` told of — its line in the bell pressed, or its
   * system banner clicked. Nothing at all behind an open dialog, where it
   * would go unseen; an artifact opens in the browser, dialog or not.
   * Whether it was done. */
  openNotification(notification: Notification): boolean;
  createWorkspace(config: SpawnConfig): void;
  /** Retry a team's failed worktree create, saying the machine's refusal. */
  retryProvisioning(wsId: string, teamId: string): void;
  /** Ask back every member a team's Resume would take, saying who is not
   * coming and why. */
  resumeTeam(wsId: string, teamId: string): void;
  /** Bring an archived workspace back, saying the machine's refusal. */
  restoreWorkspace(wsId: string): void;
  dispose(): void;
}

const UI_UNAVAILABLE_MESSAGE = "The application UI is not available";

/**
 * Plain application-policy owner. React supplies a replaceable UI port; deck
 * transitions, command registration, bootstrap and navigation ordering remain
 * app-scoped and survive render-tree churn.
 *
 * Dependencies as an OBJECT: six positional ports, two of them small
 * method bags of similar shape, is a signature where the next insertion
 * transposes silently at a call site the compiler cannot help.
 */
export interface ApplicationControllerDeps {
  openReview?(source: Extract<Notification["source"], { type: "review" }>, show: (review: ReviewDestination | null) => void): void;
  deck: DeckStore;
  plugins: ApplicationPlugins;
  orchestrator: ApplicationOrchestrator;
  paneInputFocus: PaneInputFocusPort;
  /** The stage's writer: a team entered, a pane shown, revealed or
   * minimized. */
  stage: Pick<StageActions, "enterTeam" | "show" | "reveal" | "minimize">;
  skills: SkillsLibrary;
  mcpLibrary: McpLibrary;
  /** The registry to contribute the core command set to; the process-wide one
   * unless a suite wants its own. */
  registry?: CommandRegistry;
  /** What each pane's agent is doing. Defaulted to "nothing reports" so the
   * roster degrades to what it always was rather than becoming a required
   * wiring step for every caller. */
  activityOf?: (paneId: string) => PaneActivity | undefined;
  /** What each pane's agent last said it runs on; nothing by default. */
  reportedModelOf?: CoreCommandDeps["reportedModelOf"];
  /** The role catalog's word on whether whoever asks may start an agent. */
  judgeSpawn: CoreCommandDeps["judgeSpawn"];
  /** The role catalog's word on whether whoever asks may control a team. */
  judgeControl: CoreCommandDeps["judgeControl"];
  /** What the lifecycle machine would do with a close. */
  previewClose: CoreCommandDeps["previewClose"];
  /** The models each agent offers. */
  models: CoreCommandDeps["models"];
  /** The role catalog, for the roles commands. */
  roles: CoreCommandDeps["roles"];
  /** The teams the lifecycle machine says work in a folder. */
  teamsIn(path: string): Promise<string[]>;
}

export function createApplicationController({
  openReview,
  deck,
  plugins,
  orchestrator,
  paneInputFocus,
  stage,
  skills,
  mcpLibrary,
  registry = commands,
  activityOf = () => undefined,
  reportedModelOf = () => undefined,
  judgeSpawn,
  judgeControl,
  previewClose,
  models,
  roles,
  teamsIn,
}: ApplicationControllerDeps): ApplicationController {
  const actions = createDeckActions(deck);
  let ui: ApplicationUi | null = null;
  let unregisterCommands: (() => void) | null = null;
  let started = false;
  let disposed = false;

  const requireUi = (): ApplicationUi => {
    if (!ui) throw new Error(UI_UNAVAILABLE_MESSAGE);
    return ui;
  };

  /** Say what the machine answered a person's intent, under `title`, when
   * it did not take it — a refusal is never dropped. */
  const sayRefusal = (title: string) => (outcome: IntentOutcome) => {
    const why = intentOutcomeText(outcome);
    if (why !== null) ui?.pushAlert(title, why);
  };

  /** A workspace came on screen — chosen, or brought by the stage's write
   * that shows a pane in it, once that write is done (`onScreen`): the form
   * of a new workspace closes. */
  const cameOnScreen = (onScreen: boolean) => {
    if (onScreen) ui?.setCreating(false);
  };

  const selectWorkspace = (id: string) => {
    actions.selectWorkspace(id);
    cameOnScreen(true);
  };

  // The order a team or a pane comes in front of the person in is the
  // presentation's; this owner only gives it the stage and the workspace on
  // screen.
  const activation = createPaneActivation(stage, { selectWorkspace }, paneInputFocus);
  const activateTeam = (wsId: string, teamId: string) => void activation.activateTeam(wsId, teamId);
  // A pane's workspace comes on screen by the stage's write that brings the
  // pane, as a chosen one does.
  const showPane = (wsId: string, paneId: string) => void activation.showPane(wsId, paneId).then(cameOnScreen);
  const revealPane = (wsId: string, paneId: string) => void activation.revealPane(wsId, paneId).then(cameOnScreen);

  const openTask = (wsId: string, taskId: string | null, expanded?: true) => {
    // Asked first, before the workspace changes under the person: behind
    // another dialog they would be moved and see nothing.
    if (ui?.canOpenTasks() !== true) return;
    const arrival = { from: deck.getSnapshot().activeId, to: wsId };
    selectWorkspace(wsId);
    ui.openTasks(taskId === null ? null : { workspaceId: wsId, taskId, expanded }, arrival);
  };

  /** Whether the person would see what a notification of `source` opens. */
  const seenNow = (source: Notification["source"]): boolean => {
    switch (source.type) {
      case "artifacts":
        return true;
      case "tasks":
        return ui?.canOpenTasks() === true;
      default:
        return ui?.canOpenDialog() === true;
    }
  };

  const goTo = (notification: Notification) => {
    switch (notification.source.type) {
      case "pane": {
        const { workspace, paneId } = notification.source;
        const state = deck.getSnapshot();
        const target = workspaceForNotification(
          state.workspaces,
          workspace,
        );
        if (!target) return;
        if (target.panes.some((pane) => pane.id === paneId)) {
          showPane(target.id, paneId);
        } else {
          selectWorkspace(target.id);
        }
        return;
      }
      case "plugin": {
        const source = notification.source;
        const preciseTargetResolved = followPluginNotification(
          source, deck.getSnapshot(), plugins.revealPluginView, selectWorkspace,
        );
        const section = settingsSectionForNotification(
          source,
          preciseTargetResolved,
        );
        if (section !== null) ui?.openSettings(section);
        return;
      }
      case "app": {
        ui?.openSettings(
          settingsSectionForNotification(notification.source),
        );
        return;
      }
      case "stats": {
        ui?.openUsage(notification.source.tab ?? null, notification.source.week);
        return;
      }
      case "artifacts": {
        // The external destination: resolve the LIVE URL at click time
        // (identifiers only — never a stored URL) and hand it to the
        // system browser. Fallbacks and failures live in the helper:
        // dead artifactId → the workspace index; unresolvable → a
        // silent no-op, never an error dialog off a click.
        void openArtifactFromNotification(
          notification.source,
          (workspace) =>
            workspaceForNotification(
              deck.getSnapshot().workspaces,
              workspace,
            ) !== null,
        );
        return;
      }
      case "review": {
        const source = notification.source;
        const current = () => workspaceForNotification(deck.getSnapshot().workspaces, source.workspace);
        if (current()) openReview?.(source, review => {
          if (disposed || !ui?.canOpenDialog() || !current()) return;
          if (review?.current()) ui.showReview(review);
          else ui.pushAlert(reviewTitle(source.number), reviewUnavailable);
        });
        return;
      }
      case "tasks": {
        // A workspace that is gone has no board to show — a silent no-op,
        // never an error dialog off a click.
        const { workspace, taskId } = notification.source;
        const target = workspaceForNotification(
          deck.getSnapshot().workspaces,
          workspace,
        );
        if (target) openTask(target.id, taskId, true);
        return;
      }
      default: {
        const unhandled: never = notification.source;
        void unhandled;
      }
    }
  };

  return {
    start() {
      if (started || disposed) return;
      started = true;
      void plugins.bootstrapPlugins();
      unregisterCommands = registerCoreCommands(registry, {
        deck: () => readDeck(deck),
        agents: () => ui?.agents() ?? [],
        activityOf,
        reachOf: orchestrator.reachOf,
        reportedModelOf,
        showPane,
        revealPane,
        requestCloseAgent: (wsId, paneId, label) =>
          requireUi().requestCloseAgent(wsId, paneId, label),
        stopAgent: orchestrator.stop,
        restartAgent: orchestrator.restart,
        suspendAgent: orchestrator.suspend,
        resumeAgent: orchestrator.resume,
        updateWorkspace: orchestrator.updateWorkspace,
        createPane: orchestrator.createPane,
        createTeam: orchestrator.createTeam,
        judgeSpawn,
        judgeControl,
        close: orchestrator.close,
        previewClose,
        teamActs: orchestrator.teamActs,
        suspendTeam: orchestrator.suspendTeam,
        models,
        teamsIn,
        activateTeam,
        requestSuspendTeam: (wsId, teamId) => requireUi().requestSuspendTeam(wsId, teamId),
        resumeTeam: orchestrator.resumeTeam,
        requestDisbandTeam: (wsId, teamId) => requireUi().requestDisbandTeam(wsId, teamId),
        retryProvisioning: orchestrator.retryProvisioning,
        openSettings: (sectionId) =>
          ui?.openSettings(sectionId) ?? false,
        openUsage: () => ui?.openUsage(null) ?? false,
        skills,
        mcpLibrary,
        roles,
      });
    },

    bindUi(nextUi) {
      if (disposed) return () => {};
      ui = nextUi;
      return () => {
        if (ui === nextUi) ui = null;
      };
    },

    selectWorkspace,

    activateTeam,

    showPane,

    async typeInto(paneId, text) {
      // The terminal can enter a prompt after the task card was drawn.
      const status = orchestrator.reachOf(paneId);
      if (tellInputBlock(status, activityOf(paneId)?.state === "waiting")) return "blocked";
      return typeIntoPane(paneId, status, { kind: "text", text, submit: false });
    },

    openTask,

    minimizeAgent() {
      const { workspaces, activeId, viewByWs } = deck.getSnapshot();
      const target = paneHotkeyTarget(workspaces, activeId, viewByWs, ui?.agents() ?? []);
      if (target) void stage.minimize(target.wsId, target.paneId);
    },

    // The machine answers once the pane is on the root's team: the show
    // finds it there.
    startFresh(wsId, paneId, role) {
      void orchestrator.startFresh(wsId, paneId, role).then((outcome) => {
        if (outcome.kind === "accepted") showPane(wsId, paneId);
      });
    },

    openNotification(notification) {
      if (!seenNow(notification.source)) return false;
      goTo(notification);
      return true;
    },

    // The form closes at once; the workspace lands, active, by the
    // machine's command — or the machine's refusal is said.
    createWorkspace(config) {
      ui?.setCreating(false);
      void orchestrator.createWorkspace(config).then(sayRefusal("Couldn't create the workspace"));
    },

    // The tile's and the crumb's Retry: the team turns to creating by the
    // machine's command — or the machine's refusal is said.
    retryProvisioning(wsId, teamId) {
      void orchestrator.retryProvisioning(wsId, teamId).then(sayRefusal("Couldn't retry the worktree"));
    },

    // A team's Resume, from its card, its crumb and the empty grid: every
    // member that is not coming back is said, by name.
    resumeTeam(wsId, teamId) {
      const agents = ui?.agents() ?? [];
      void askForTeamBack(orchestrator.resumeTeam, deck.getSnapshot().workspaces, agents, wsId, teamId).then(
        (refused) => {
          if (refused !== null) ui?.pushAlert("Can't resume the team", refused);
        },
      );
    },

    // Restore from the Workspaces window: the workspace comes back by the
    // machine's command — or the machine's refusal is said.
    restoreWorkspace(wsId) {
      const ws = findWorkspace(deck.getSnapshot().workspaces, wsId);
      if (!ws) return;
      void orchestrator.restore({ id: ws.id, instance: ws.instance }).then(sayRefusal("Couldn't restore the workspace"));
    },

    dispose() {
      if (disposed) return;
      disposed = true;
      ui = null;
      unregisterCommands?.();
      unregisterCommands = null;
    },
  };
}
