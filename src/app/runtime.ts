import { findWorkspaceByRef, paneFolders, remoteEndpointOf, type Pane, type ProjectFolder, type Workspace } from "../domain/deck";
import { listApplications, openPath, openUrl, resolveLinkPath } from "../ipc/app";
import { readImageTempPath, readText, writeText } from "../ipc/clipboard";
import { log } from "../ipc/log";
import { pendingIpcCallbacks } from "../ipc/ipcCallbacks";
import { askBannerPermission, bannerPermission } from "../ipc/notify";
import { rolesControl, rolesResolve, rolesSpawn, rosterDoors } from "../ipc/roles";
import { pointerInWindow, pointerOnWindow, windowSubscribe } from "../ipc/window";
import { probeWorktree } from "../ipc/worktree";
import { contributionSupportsResume } from "../plugins/agents/implementation";
import { createIpcHealthLog } from "./ipcHealthLog";
import {
  createAgentOrchestrator,
  type AgentCatalogPort,
} from "./agentOrchestrator";
import { createAgentStatusChannel } from "./agentStatusChannel";
import { createApplicationController } from "./applicationController";
import { listenBannerClicks } from "./bannerClicks";
import { createAgentDoors } from "./agentDoors";
import type { DeckPage } from "../ipc/state";
import { createDeckPersistence } from "./deckPersistence";
import { createDeckActions } from "./deckActions";
import { createDeckStore } from "./deckStore";
import { cancelDragOnDeck } from "./deckDragCancel";
import { createDragManager } from "../ui/dragManager";
import { titleAgentOf } from "./titleAgent";
import {
  DownloadManager,
  tauriDownloadBackend,
  type DownloadBackend,
} from "./downloadManager";
import { createFileAccess, createFileOpenManager } from "./fileOpenManager";
import { createJournalPersistence } from "./journalPersistence";
import { handOverTeams } from "./teamsHandover";
import type { UsageSession } from "../ipc/generated/usage/UsageSession";
import { usageEndAnswered, usageTeamsKnown } from "../ipc/usageBooking";
import { usageAsk } from "../ipc/usageFigures";
import { usageAwardsShown, usageDigestShown, usagePageListens } from "../ipc/usageNotices";
import { repairApply, repairKeep, repairUndo, usageFilesRead, usagePageReads } from "../ipc/usageRepair";
import type { StatsTab } from "../domain/usage/statsTabs";
import type { CommandRegistry } from "../domain/commands";
import { commands } from "./commandRegistry";
import { createReviewMail } from "./mail/reviewMail";
import { createMailService, wakePaneForMail } from "./mail";
import { createMcp } from "./mcp";
import { reviewSeats } from "./mcp/reviewSeats";
import type { BuiltinAccess } from "./mcp/builtinAccess";
import { ipcMcpStorage } from "../ipc/mcpLibraryStorage";
import { createPaneIdentity } from "./mcp/paneIdentity";
import { peekPaneSpawnSpec, planReports, spawnPluginAccess } from "./spawnSpecs";
import { createArtifactsPolicy } from "./artifacts/policy";
import { registerArtifactCommands } from "./systemCommands";
import { artifactChanges } from "./artifacts/changes";
import { artifactsEnableStatus } from "./artifacts/enableStatus";
import { announceArtifact } from "./artifacts/producers";
import { artifactsDisable, artifactsEnable } from "../ipc/artifacts";
import { arrangementAsk, arrangementFeed as feedArrangement, arrangementFrame, arrangementSubscribe, arrangementTile, arrangementTrack, arrangementZones } from "../ipc/arrangement";
import { createArrangementFeed, probeChrome } from "./arrangementFeed";
import { createStageFrames } from "./stageFrames";
import { createWindowPhase } from "./windowPhase";
import { createStageMeasure } from "./stageMeasure";
import { firstSizeKey, tileAskOf } from "../presentation/stage/frameKey";
import { createDeckWrites } from "./deckWrites";
import { createStageActions } from "./stageActions";
import { createStageGesture } from "./stageGesture";
import { createHintChannel } from "./hintChannel";
import {
  askLease,
  beginDetach,
  bootHandshake,
  previewFolderChange,
  previewIntent,
  previewTeamTarget,
  previewMcpTeam,
  readFolderUsage,
  releaseLease,
  reportApplied,
  reportDeckSaved,
  reportExit,
  reportHookEnded,
  sendIntent,
  sendStartFacts,
  subscribeLifecycle,
} from "../ipc/lifecycle";
import { pickFolder } from "../ipc/dialogs";
import { createGitOperations } from "./plugins/gitOperations";
import { createSizeMoves } from "./sizeMoves";
import { createPlanInputs } from "./planInputs";
import type { DeckLoad } from "../domain/lifecycle";
import { createLifecycleSnapshot } from "./lifecycleSnapshot";
import { connectLifecycle, sessionHistory } from "./lifecycle/connection";
import type { WorkspaceRef } from "../domain/workspaceInstance";
import type { ExistingTeamTarget } from "../ipc/generated/lifecycle/ExistingTeamTarget";
import type { FolderUsageRead } from "../ipc/generated/lifecycle/FolderUsageRead";
import type { FolderChange } from "../ipc/generated/lifecycle/FolderChange";
import type { TeamId } from "../ipc/generated/lifecycle/TeamId";
import type { TeamTargetPreview } from "../ipc/generated/lifecycle/TeamTargetPreview";
import type { Outcome } from "../ipc/generated/lifecycle/Outcome";
import type { FolderUsage } from "../ipc/generated/lifecycle/FolderUsage";
import { createSavedDeckReporter } from "./lifecycle/savedDeck";
import { createDeckCommands } from "./lifecycle/deckCommands";
import { createMailOwner } from "./lifecycle/mail";
import { createNoticesOwner } from "./lifecycle/notices";
import { createPluginsOwner } from "./lifecycle/plugins";
import { createStandingAnnouncer } from "./lifecycle/standing";
import { standingNotice } from "../presentation/lifecycleWords";
import { deckNoticeWords } from "../presentation/deckWords";
import { heldBoard } from "../presentation/tasks/boardView";
import { createReferenceOpener } from "./tasks/openReference";
import { createTasksFeature } from "./tasks/tasksFeature";
import { tasksEnableStatus } from "./tasks/enableStatus";
import { announceLanded } from "./tasks/producers";
import {
  tasksEnable,
  tasksFind,
  tasksIntent,
  tasksMeasure,
  tasksMeasureLabel,
  tasksNewBlockers,
  tasksOpen,
  tasksRead,
  tasksRestoreBackup,
  tasksSearch,
  tasksPaletteSearch,
  tasksStartEmpty,
  tasksStatus,
  tasksSubscribe,
  tasksTask,
} from "../ipc/tasks";
import { createPaneAttribution } from "./paneAttribution";
import { createPluginDeckBridge } from "./pluginDeckBridge";
import { createPluginManager, type BuiltinPlugins } from "./pluginManager";
import {
  acquirePane,
  closePane,
  isPaneLaunched,
  livePaneSession,
  paneLaunched,
  paneOfSession,
  paneOpened,
  paneSessionState,
  paneUsesSharedService,
  panePanel,
  subscribeSessions,
  onPaneStarting,
} from "./ptyManager";
import { reportPaneEntry, subscribePaneComposerTouched, subscribePaneEntries } from "./paneKeys";
import { TERMINAL_THEME } from "@keepdeck/terminal-kit";
import { claimTerminals, setTerminalHistory } from "../ipc/terminal";
import { TERMINAL_TEXT, terminalTheme } from "../presentation/terminal/terminalTheme";
import { createTerminalWindow } from "./terminalWindow";
import {
  nudgeBridgePane,
  replyToBridgeHook,
} from "../ipc/status";
import { createSessionBinding, type AcceptedBinding } from "./sessionBinding";
import { createReviewNotices } from "./reviewNotices";
import { notificationCenter, notify } from "./notificationCenter";
import { createAgentStatusTracker } from "./agentStatusTracker";
import { createSessionIndexManager } from "./sessionIndexManager";
import { createPaneLifecycle } from "./paneLifecycle";
import { listenCompanionDeclines, listenPaneCompanions } from "./paneCompanions";
import { listenPaneUnbinds } from "./paneUnbinding";
import { createAssignmentPort } from "./lifecycle/reassign";
import { createRoleDelivery } from "./roleDelivery";
import { seatOf } from "../domain/mail";
import { createRole, getRoleCatalog } from "./roleCatalogManager";
import { getSettings, initSettings, subscribeSettings } from "./settingsManager";
import { createSpawnContextSource } from "./spawnContextSource";
import { limitsAnnounced, limitsClaim, limitsPaneAnew, limitsSubscribe } from "../ipc/limits";
import { modelCatalogAsk, modelCatalogReadEnded, modelCatalogSource, modelCatalogSubscribe } from "../ipc/modelCatalog";
import { createLimitsFeed } from "./limitsFeed";
import { createLimitsIntake } from "./limitsIntake";
import { createModelCatalogs } from "./modelCatalogs";
import { createNoticeCarrier } from "./noticeCarrier";
import { createPaneModels } from "./paneModels";
import { createPaneUsage } from "./paneUsage";
import { createUsageChannel } from "./usageChannel";
import { createUsageFeed, usageLedger } from "./usageFeed";
import { sessionFiles } from "./usageProof";
import { createEndReader } from "./usageEnd";
import { createUsageReadings } from "./usageReadings";
import { createUsageRepairFeed } from "./usageRepairFeed";
import { armRefusals } from "./armRefusals";
import { stagingTrims } from "./stagingTrims";
import { createCwdArming } from "./cwdArming";
import { createSkillsLibrary } from "./skillsLibrary";
import { ipcSkillsStorage } from "../ipc/skillsStorage";
import { deckViewOf } from "./worktrees";
import { createSkillsStaging, createWorktreePlantings } from "./worktreePlantings";
import { createPaneInputFocusController } from "../presentation/paneInputFocusController";
import { createPaneViewActions } from "../presentation/paneViewActions";
import type {
  ClipboardPort,
  DirectoryProbePort,
  HostLoggerPort,
  NotificationPermissionPort,
  ShellPort,
  WindowPointerPort,
} from "../presentation/hostPorts";

/** Which CLI a pane runs, or null when the deck no longer holds it. */
function paneAgentTypeOf(
  deck: ReturnType<typeof createDeckStore>,
  paneId: string,
): string | null {
  for (const workspace of deck.getSnapshot().workspaces) {
    const pane = workspace.panes.find((candidate) => candidate.id === paneId);
    if (pane) return pane.agentType;
  }
  return null;
}

/** The live agent contributions as the orchestrator needs them. */
function agentCatalogPort(
  plugins: ReturnType<typeof createPluginManager>,
): AgentCatalogPort {
  const registry = plugins.pluginRegistries.agents;
  return {
    entries: () => new Map(registry.list().map(({ entry }) => [
      entry.id, { command: entry.detect.bin, supportsResume: contributionSupportsResume(entry) },
    ])),
    ready: () => plugins.bootstrapPlugins(),
    subscribe: registry.subscribe,
  };
}

/** Application composition root and owner of app-lifetime services.
 *
 * `registry` is the command registry every owner below contributes to —
 * the process-wide one by default, and a fresh one where two runtimes must
 * coexist (a test): the mail commands are registered for a runtime's whole
 * life, and one registry cannot hold two of them. `builtins` are the
 * built-in plugins: the app's own by default, the test plugin where the page
 * runs on the host harness. */
export function createAppRuntime(
  { page, revision }: DeckPage,
  downloadBackend: DownloadBackend = tauriDownloadBackend,
  registry: CommandRegistry = commands,
  builtins?: BuiltinPlugins,
) {
  const reviews = createReviewNotices(notify);
  const downloads = new DownloadManager(downloadBackend);
  // A plugin's own process belongs to the workspace on screen when it is
  // started; the deck store is built below, and read only at a launch. A
  // terminal a plugin keeps waits for the window's claim, built below too.
  const plugins = createPluginManager(
    downloads,
    {
      lease: askLease,
      workspace: () => {
        const { activeId, workspaces } = deckStore.getSnapshot();
        const active = workspaces.find((ws) => ws.id === activeId);
        return active ? { id: active.id, instance: active.instance } : null;
      },
      claimed: () => terminals.claimed(),
    },
    registry,
    builtins,
    createGitOperations(() => deckStore.workspaceRoots(), undefined, {
      requested: (): number => orchestrator.startFacts.seq(),
      taken: (): number | null => lifecycleConnection.taken(),
      failed: (): boolean => lifecycleConnection.failed(),
      subscribe: listener => lifecycleConnection.subscribe(listener),
    }, {
      onReviewScope: reviews.select,
      pickParent: () => pickFolder("Choose a parent folder for the working directory"),
      workspaces: () => deckStore.getSnapshot().workspaces,
      selectWorkspace: id => application.selectWorkspace(id),
      async createWorkspace(cwd): Promise<boolean> {
        const result = await orchestrator.createWorkspace({ name: "", cwd, worktreeBaseDir: null });
        return result.kind === "accepted";
      },
    }),
    { capture: path => fileAccess.capture(path), selected: (): void => fileOpen.supersede() },
  );
  /** How a pane reads, for anything that has to name one. Read per call — a
   * plugin can be installed or removed while the deck is up. */
  const agentLabels = () => plugins.pluginRegistries.agents.list().map(({ entry }) => titleAgentOf(entry));
  const deckStore = createDeckStore(undefined, agentLabels, revision + 1);
  const fileAccess = createFileAccess(deckStore);
  const fileOpen = createFileOpenManager(
    () => plugins.pluginRegistries.fileOpeners.list(),
    openPath,
    (message) => log.warn("web:file-open", message),
    fileAccess,
    resolveLinkPath,
  );
  // The page life's one owner of pointer drags: one session for the whole
  // app, whichever view starts it — ended when the deck moves what it
  // stands on.
  const drags = createDragManager();
  const stopDragCancel = cancelDragOnDeck(deckStore, drags);
  const paneInputFocus = createPaneInputFocusController();
  // The window's terminals, claimed at the start: what they tell reaches
  // the session registry and the panes' entry lane.
  const terminals = createTerminalWindow({
    claim: (onFact) => claimTerminals(terminalTheme(TERMINAL_THEME), TERMINAL_TEXT, onFact),
    history: setTerminalHistory,
    scrollback: { current: () => getSettings()?.scrollback ?? null, subscribe: subscribeSettings },
    sessions: { launched: paneLaunched, paneOf: paneOfSession },
    entered: reportPaneEntry,
  });
  // The window's phase, heard from the start on, and the page's shell laid
  // by it, with the fact of the settled window the shell stands in.
  const windowPhase = createWindowPhase({ subscribe: windowSubscribe });
  // The stage as the page last measured it, in the shell the window's phase
  // lays: the terminal surface measures it in each frame.
  const stageMeasure = createStageMeasure();
  // The page's half of the arrangement's machine: the stage's chrome fed to
  // it once per page life, the deck's members and the forks' arrivals, and
  // its snapshot heard from the start on.
  const arrangementFeed = createArrangementFeed({ feed: feedArrangement, subscribe: arrangementSubscribe, deck: deckStore });
  /** What a pane's first size is asked by: its tile in its team's frame —
   * open on the stage or not — at the stage as last measured. */
  const tileAskFor = (ws: Workspace, pane: Pane) => {
    const view = deckStore.getSnapshot().viewByWs[ws.id];
    return tileAskOf(ws, view, pane, stageMeasure.current());
  };
  /** What a first size is measured by beyond its ask. */
  const sizeMoves = createSizeMoves({ window: windowPhase, arrangement: arrangementFeed });
  // The frames the stage lays its teams in, by key: those of every
  // workspace on the stage filled once the machine took this page's deck,
  // so a workspace is shown at once; those of a deck about to be written
  // prepared before it is.
  const stageFrames = createStageFrames({ deck: deckStore, door: arrangementFrame, feed: arrangementFeed });
  // The deck's one queue of writes: its writers write through it one step at
  // a time, each step only once the forks it seats are answered by the
  // arrangement and the frames of the deck it makes are in.
  const deckWrites = createDeckWrites(deckStore, stageFrames, arrangementFeed);
  // The page's one hint over the deck: the hint shown now and the timer that
  // takes it down; HintHost draws it.
  const hints = createHintChannel();
  // The stage's writer: the view's actions that move a frame's key — a team
  // entered or left, a pane minimized, back from the tray, maximized, woken,
  // revealed, a team's shape asked of the arrangement — each one write of
  // that queue.
  const stageActions = createStageActions(deckWrites, hints, { ask: arrangementAsk });
  const paneViewActions = createPaneViewActions(stageActions, paneInputFocus, deckStore);
  // A gesture over the stage — a divider's, a corner's, a tile's moved by
  // its header: every terminal's size held while it lasts, the press's
  // picture the stage shows meanwhile — its track and frames, or a move's
  // zones, asked of the arrangement at the stage's last measure — and its
  // release and double-click asked as items of the team's shape.
  const stageGesture = createStageGesture({ track: arrangementTrack, frame: arrangementFrame, zones: arrangementZones, stage: stageActions, measure: stageMeasure });
  // A deck command is durable only once a saved deck at or past its
  // revision is on disk. A revision can advance without a file write.
  const savedDeck = createSavedDeckReporter({
    report: saved => reportDeckSaved(page, saved),
    warn: (message) => log.warn("web:lifecycle", message),
  });
  // How the stored deck was read, when the person should know — a file too
  // old to open, set aside — is said once, here, on the launch that did it:
  // an empty deck with no word is not something to puzzle out.
  const deckPersistence = createDeckPersistence(
    deckStore,
    page,
    (notice) => notify({ ...deckNoticeWords(notice), source: { type: "app" } }),
    (revision) => savedDeck.saved(revision),
  );
  // How the deck loaded, once it has — what the lifecycle's handshake waits
  // for too: the arrangement is told the deck's members with it.
  const deckLoaded = new Promise<DeckLoad>((resolve) => {
    const stop = deckPersistence.subscribe(() => {
      const { load } = deckPersistence.getSnapshot();
      if (load === null) return;
      stop();
      resolve(load);
    });
  });
  // The MCP feature: the transport service and the user's library, wired to
  // each other once behind one door.
  const builtinAccess: BuiltinAccess = {
    workspaces: () => deckStore.getSnapshot().workspaces,
    liveSession: livePaneSession,
    shared: paneUsesSharedService,
    panel: panePanel,
    reachOf: pane => orchestrator.reachOf(pane),
    activation: id => plugins.pluginHost.builtinActivation(id),
  };
  const seats = reviewSeats(page, builtinAccess);
  const mcp = createMcp({
    storage: ipcMcpStorage,
    registry,
    builtinAccess: { ...builtinAccess, epoch: seats.epoch },
    identify: createPaneIdentity({
      workspaces: () => deckStore.getSnapshot().workspaces,
      agents: agentLabels,
    }),
  });
  // Fleet artifacts: the enable policy (store + display server ride the
  // one Rust pair) and the command registration, gated on BOTH edges —
  // the artifacts setting AND the CONFIRMED mcp socket (the registry IS
  // the MCP projection; the tools exist only while both hold). The
  // disposer pattern makes re-registration idempotent on either edge.
  // The enable's settled state: `null` = unknown/unsettled, `true` =
  // confirmed by the backend, `false` = the last transition FAILED
  // (contention, fault). The registration gate consumes this — a failed
  // enable must RETRACT the tools even while the setting reads On,
  // or the toggle advertises artifact tools that every call refuses.
  let artifactsEnableOk: boolean | null = null;
  const artifactsPolicy = createArtifactsPolicy(
    {
      artifacts: () => getSettings()?.artifacts ?? null,
      subscribe: subscribeSettings,
    },
    { enable: artifactsEnable, disable: artifactsDisable },
    (transition) => {
      // A failed transition MUST be visible somewhere, and each half of
      // that has ONE owner: the policy logs the failed call (it is the
      // one that made it), the gate retraction below is the behavior,
      // and the status keeps the REASON — the only copy of it, since the
      // store itself knows nothing but that it is closed. Logging here
      // as well printed every backend refusal twice, in the same words.
      artifactsEnableOk = transition.ok;
      artifactsEnableStatus.record(transition);
      // The claim also gates the bundled skills tier. Every launch stages
      // afresh and reads the claim then — but what earlier stages said they
      // could not hand out whole was said under the old claim (the tier
      // takes room in the view), and a stage already in flight would say it
      // after the flip: both are forgotten here, as on a library write.
      // TDZ-safe: a report fires only from the policy's chain microtasks and
      // createAppRuntime is synchronous, so `worktrees` (bound later) exists
      // before any report can run.
      worktrees.invalidateSkills();
      reconcileArtifactCommands();
    },
  );
  let disposeArtifactCommands: (() => void) | null = null;
  const reconcileArtifactCommands = () => {
    const shouldRun =
      (getSettings()?.artifacts ?? false) &&
      artifactsEnableOk === true &&
      mcp.service.status().socket !== null;
    if (shouldRun && disposeArtifactCommands === null) {
      disposeArtifactCommands = registerArtifactCommands(
        registry,
        {
          deck: () => deckStore.getSnapshot(),
          announce: (event) =>
            announceArtifact(event, {
              workspaces: () => deckStore.getSnapshot().workspaces,
            }),
          changed: () => artifactChanges.changed(),
        },
      );
    } else if (!shouldRun && disposeArtifactCommands !== null) {
      disposeArtifactCommands();
      disposeArtifactCommands = null;
    }
  };
  const stopArtifactWiring = [
    subscribeSettings(reconcileArtifactCommands),
    mcp.service.subscribe(reconcileArtifactCommands),
  ];
  reconcileArtifactCommands();
  // Tasks: the whole feature on the page — the boards opened, the feed of
  // the boards and the doors to them, the task_* commands, the human's
  // notifications — as one owner; only its ports are bound here, each once.
  // The boards are their machines', and so is whether a caller is closing.
  const tasks = createTasksFeature({
    registry,
    workspaces: () => deckStore.getSnapshot().workspaces,
    doors: {
      read: tasksRead,
      find: tasksFind,
      intent: tasksIntent,
      task: tasksTask,
      newBlockers: tasksNewBlockers,
      search: tasksSearch,
      paletteSearch: tasksPaletteSearch,
      measure: tasksMeasure,
      measureLabel: tasksMeasureLabel,
      status: tasksStatus,
      restoreBackup: tasksRestoreBackup,
      startEmpty: tasksStartEmpty,
    },
    channel: { subscribe: tasksSubscribe, open: tasksOpen, warn: (message) => log.warn("web:tasks", message) },
    socket: { up: () => mcp.service.status().socket !== null, subscribe: mcp.service.subscribe },
    enable: tasksEnable,
    announce: (landed, board) => announceLanded(landed, board, { workspaces: () => deckStore.getSnapshot().workspaces }),
    status: tasksEnableStatus,
  });
  const journalPersistence = createJournalPersistence(
    deckStore,
    deckPersistence,
    () => lifecycleSnapshot.current()?.missingBindings,
  );
  void handOverTeams({
    deckLoaded,
    journalRead: journalPersistence.read,
    workspaces: () => deckStore.getSnapshot().workspaces,
    send: usageTeamsKnown,
    warn: (message) => log.warn("web:usage", message),
  });
  let sessionBinding: ReturnType<typeof createSessionBinding> | null = null;
  const spawnContext = createSpawnContextSource(journalPersistence.lastModel);
  // How the providers' limits stand, as the core tells it, and what the
  // panes' sessions say of them on its way there.
  const limits = createLimitsFeed(limitsSubscribe);
  const limitsIntake = createLimitsIntake({ claim: limitsClaim, anew: limitsPaneAnew });
  // The models each agent offers: the page's one door to the lists.
  const modelCatalogs = createModelCatalogs(plugins.pluginRegistries.agents, {
    subscribe: modelCatalogSubscribe,
    source: modelCatalogSource,
    readEnded: modelCatalogReadEnded,
    ask: modelCatalogAsk,
    cliVersion: plugins.agentCliVersion,
    knownVersion: plugins.agentBinVersion,
  });
  const figures = { ask: usageAsk, ledger: usageLedger };
  const usageFeed = createUsageFeed<StatsTab>(figures);
  const streakFeed = createUsageFeed<"streak">(figures);
  const filesOf = async ({ agent, id }: UsageSession) => {
    const proof = agentEntry(agent)?.usage?.proof;
    return proof ? await sessionFiles(proof, id) : [];
  };
  const usageRepair = createUsageRepairFeed({
    ledger: usageLedger,
    files: filesOf,
    doors: { apply: repairApply, keep: repairKeep, undo: repairUndo },
  });
  const usageReadings = createUsageReadings({
    onAsk: usageLedger.onAsk,
    agentsLoaded: plugins.bootstrapPlugins,
    files: filesOf,
    end: createEndReader((agentId) => {
      const agent = agentEntry(agentId);
      return agent ? { usage: agent.usage, status: agent.status?.tail } : null;
    }),
    doors: {
      // Not before there is a channel for what is asked then.
      pageReads: () => usageLedger.init().then(usagePageReads),
      filesRead: usageFilesRead,
      endRead: usageEndAnswered,
    },
  });
  // The live telemetry stores (usage, activity) and the retire owner over
  // them. Runtime state like the deck store: the orchestrator retires panes
  // and the bridge channels report in with no component mounted.
  const paneUsage = createPaneUsage(limitsIntake.anew);
  const paneModels = createPaneModels(createDeckActions(deckStore).conversationRan);
  const statusTracker = createAgentStatusTracker();
  // The session-search index's freshness owner — needs are declared by
  // surfaces (browser, spawn picker), when to scan is decided here.
  const sessionIndex = createSessionIndexManager(
    plugins.pluginRegistries.agents,
    { stores: plugins.historyStores },
  );
  /** Whether the pane's process was launched able to report — asked by
   * attribution, the status channel and mail alike, so read in one place. */
  const paneReports = (paneId: string) => planReports(peekPaneSpawnSpec(paneId));
  // Who may speak for a pane. Built before the lanes that ask it, and handed
  // to each as a value, so identity, usage and status cannot drift apart on
  // a question all three have to answer the same way.
  const attribution = createPaneAttribution({
    workspaces: () => deckStore.getSnapshot().workspaces,
    reports: paneReports,
    slot: paneSessionState,
    restartsConversation: (agentId, report) =>
      agentEntry(agentId)?.binding?.restartsConversation?.(report) ?? false,
    swapSources: (agentId) => agentEntry(agentId)?.binding?.swapSources ?? [],
  });
  // Mail exists only while its Experimental toggle is on, so the lifecycle
  // owner looks it up instead of holding it — hence the forward reference.
  const lifecycle = createPaneLifecycle(
    paneUsage,
    paneModels,
    statusTracker,
    attribution,
    () => mail.current(),
    (paneId) => sessionsBegun.forEach((listener) => listener(paneId)),
  );
  /** Panes whose agent just started a conversation with no memory of the
   * last. A plain fan-out rather than a store: nothing needs the history,
   * only the moment. */
  const sessionsBegun = new Set<(paneId: string) => void>();
  const onSessionBegan = (listener: (paneId: string) => void) => {
    sessionsBegun.add(listener);
    return () => sessionsBegun.delete(listener);
  };
  /** The bindings the binding lane accepts, for the owners built before it:
   * the lane is built at start. */
  const bindingListeners = new Set<(bound: AcceptedBinding) => void>();
  const onBound = (listener: (bound: AcceptedBinding) => void) => {
    bindingListeners.add(listener);
    return () => bindingListeners.delete(listener);
  };
  /** The whole mail feature, as one create and one dispose. What it is made
   * of — the queue, the commands, both delivery channels, the reply memory,
   * the standing-presence — composes inside it; these are only the ports it
   * cannot build for itself. */
  const agentEntry = (agentId: string) =>
    plugins.pluginRegistries.agents
      .list()
      .find(({ entry }) => entry.id === agentId)?.entry;
  // The deck's owner: every lifecycle command it carries and the one roster
  // change an agent asks run in its one queue, each judged by the role
  // catalog before it writes, and writes through the deck's one queue of
  // writes. The orchestrator is built below; the tray question is asked per
  // suspend, and the start facts are read as a command is carried, which is
  // only once this runtime is whole — so the forward reference is never read
  // early.
  const assignments = createAssignmentPort({
    state: paneSessionState,
    activity: (pane) => mail.answering(pane) ? undefined : statusTracker.activityOf(pane),
    view: (pane) => lifecycleSnapshot.current()?.starts?.panes[pane],
    onBound,
    subscribe: (listener) => lifecycleSnapshot.subscribe(listener),
    send: sendIntent,
  });
  // Every deck transition, including a journal flush, advances the
  // start facts. An agent declaration can change even without a pane.
  async function withFolderFacts<T>(
    { id, instance }: WorkspaceRef, folderId: string, unavailable: T,
    check: (read: FolderUsageRead, current: () => boolean) => Promise<T>,
    scope: "project" | "all" = "project",
  ): Promise<T> {
    if (await lifecycleConnection.published() === null) return unavailable;
    const seq = orchestrator.startFacts.seq();
    const { records, incomplete, journalLines } = journalPersistence.current();
    const history = sessionHistory({ records: scope === "all" ? records : { [id]: records[id] ?? [] }, incomplete });
    let changed = false;
    const stop = agents.subscribe(() => { changed = true; });
    try {
      const supportsResume = Object.fromEntries([...agents.entries()].map(([key, entry]) => [key, entry.supportsResume]));
      const current = () => !changed && !lifecycleConnection.failed() && seq === orchestrator.startFacts.seq();
      return await check({ page, seq, workspace: id, instance, folderId, history, journalLines, supportsResume }, current);
    } finally {
      stop();
    }
  }

  const deckOwner = createDeckCommands(deckStore, deckWrites, rosterDoors, {
    assignments,
    confirmTeam(id, ws, folderId, write) {
      const failed: Outcome = { kind: "rejected", why: { kind: "historyUnavailable" } };
      return withFolderFacts<Outcome>(ws, folderId, failed, async (read, current) => {
        const reply = await beginDetach(id, read);
        if (reply.kind !== "answered" || reply.answer.kind !== "teamTarget" || reply.answer.op !== id.op) return failed;
        return write(current, reply.answer.destination);
      }, "all");
    },
    confirmDetach(id, ws, folderId, write) {
      const failed: Outcome = { kind: "rejected", why: { kind: "historyUnavailable" } };
      return withFolderFacts<Outcome>(ws, folderId, failed, async (read, current) => {
        const reply = await beginDetach(id, read);
        if (reply.kind !== "answered" || reply.answer.kind !== "accepted" || reply.answer.op !== id.op) return failed;
        return write(current);
      });
    },
    plannedRoleId: (pane) => peekPaneSpawnSpec(pane)?.roleId,
    storeId: sessionIndex.storeId,
    suspendedToTray: () => getSettings()?.suspendedAgentPlacement === "tray",
    facts: {
      names: (target) => orchestrator.startFacts.names(target),
      seq: () => orchestrator.startFacts.seq(),
      clearing: (pane, conversation) => orchestrator.startFacts.clearing(pane, conversation),
    },
    due: (id) => lifecycleSnapshot.due(id),
  });
  const rolePane = (id: string) => {
    for (const ws of deckStore.getSnapshot().workspaces) {
      const pane = ws.panes.find((candidate) => candidate.id === id);
      if (pane) return pane;
    }
    return null;
  };
  const roleDelivery = createRoleDelivery(
    (id) => {
      const pane = rolePane(id);
      return pane ? seatOf(pane) : null;
    },
    (id) => {
      // A thin client never binds a local conversation.
      const pane = rolePane(id);
      return !!pane && remoteEndpointOf(pane) === null && !!agentEntry(pane.agentType)?.status?.mail?.roleContext;
    },
  );
  const mail = createMailService(
    {
      roles: roleDelivery,
      registry,
      deck: {
        workspaces: () => deckStore.getSnapshot().workspaces,
        subscribe: deckStore.subscribe,
        restoring: () => deckPersistence.getSnapshot().restoring,
        reassign: deckOwner.reassign,
        resolve: rolesResolve,
        agentTypeOf: (paneId) => paneAgentTypeOf(deckStore, paneId),
        // The orchestrator owns the run question and is built below — mail
        // asks it per send, so the forward reference is never read early.
        reachOf: (paneId) => orchestrator.reachOf(paneId),
      },
      roleCatalog: getRoleCatalog,
      boardOf: (workspaceId) => heldBoard(tasks.access.feed.view(workspaceId)),
      agents: {
        statusOf: (agentId) => agentEntry(agentId)?.status,
        // Through the agent's DECLARED bin. The walk from an agent id to
        // that bin lives in one place (`binOfAgent`), so nothing out here
        // repeats it.
        versionOf: plugins.agentBinVersion,
        onAgentsChanged: plugins.pluginRegistries.agents.subscribe,
        // Fire and forget: the port answers from its own cache — which a
        // re-detection drops, so a repeat is how a forgotten version is
        // learned again — and nothing in the render path may wait on a
        // process starting. The
        // catch is what makes "cannot be awaited" true rather than merely
        // intended — a discarded promise that rejects is an unhandled one.
        learnVersion: (agentId) => {
          void plugins.ensureAgentVersion(agentId).catch(() => {});
        },
      },
      status: {
        activityOf: statusTracker.activityOf,
        reports: paneReports,
        subscribe: statusTracker.subscribe,
        onContextRebuilt: statusTracker.onContextRebuilt,
      },
      subscribeChannels: subscribeSessions,
      onSessionBegan,
      onProcessStarting: onPaneStarting,
      terminal: { wake: wakePaneForMail },
      composer: { subscribe: subscribePaneComposerTouched },
      bridge: {
        reply: replyToBridgeHook,
        nudge: nudgeBridgePane,
        hasCompanion: (paneId) => attribution.hasCompanion(paneId),
      },
      lifecycle: { forgotten: (source) => lifecycleSnapshot.forgotten(source) },
    },
  );
  const reviewInbox = createReviewMail(mail.current, () => deckStore.getSnapshot().workspaces, livePaneSession);
  // Where an arming pass's refusals land for the skills surface to read.
  // A standing condition, not an event: republished on every pass, so the
  // list ends the moment the user's own file moves out of the way.
  const worktrees = createWorktreePlantings(
    createSkillsStaging(deckViewOf(() => deckStore.getSnapshot().workspaces), stagingTrims),
  );
  // The machine's snapshot, and the owners its commands are carried by. The
  // launch-state and fork-step owners are the orchestrator's, built below;
  // a command is carried only after this runtime is whole.
  const lifecycleSnapshot = createLifecycleSnapshot({
    owners: {
      deck: deckOwner,
      mail: createMailOwner({
        forget: (paneIds) => mail.current()?.forget(paneIds),
        retain: (liveIds) => mail.current()?.retain(liveIds),
      }),
      notices: createNoticesOwner({ notify }),
      plugins: createPluginsOwner({ releaseWorkspace: plugins.releasePluginTerminals }),
      runState: { carry: (due) => orchestrator.runState.runState.carry(due) },
      forkStep: { carry: (due) => orchestrator.runState.forkStep.carry(due) },
    },
    answer: (id, outcome) => reportApplied(page, id, outcome),
    hookEnded: reportHookEnded,
    warn: (message) => log.warn("web:lifecycle", message),
  });
  // The library takes only the staleness half of the worktree manager: a write
  // has to drop the staged views the next pane spawn would inject.
  const skills = createSkillsLibrary({
    storage: ipcSkillsStorage,
    staging: worktrees,
  });
  /** The plugin side of launching a pane, through its own narrow port —
   * built once, shared by everything that launches or asks about panes. */
  const spawnPlugins = spawnPluginAccess(plugins);
  /** What a plan for an agent is built from beyond the deck and its pane. */
  const planInputs = createPlanInputs({
    agents: plugins.pluginRegistries.agents,
    settings: { of: (pluginId) => getSettings()?.plugins.values[pluginId], subscribe: subscribeSettings },
    mcp: { socket: () => mcp.service.status().socket, subscribe: mcp.service.subscribe },
    library: mcp.library,
  });
  const agents = agentCatalogPort(plugins);
  const orchestrator = createAgentOrchestrator({
    deck: deckStore,
    releaseTerminal: attribution.releaseTerminal,
    seatOf: assignments.observe,
    spawnContext,
    agents,
    sessions: {
      subscribe: subscribeSessions,
      state: paneSessionState,
      isLaunched: isPaneLaunched,
      acquire: acquirePane,
      opened: paneOpened,
      close: closePane,
    },
    plugins: spawnPlugins,
    probe: probeWorktree,
    skills: worktrees,
    mcpAccess: (target) => mcp.service.access(target),
    armCwd: createCwdArming({ worktrees, refusals: armRefusals, lease: askLease, release: releaseLease }),
    planInputs,
    lifecycle,
    transcripts: sessionIndex,
    bindings: { subscribe: onBound },
    machine: {
      published: (): Promise<number | null> => lifecycleConnection.published(),
      send: sendIntent,
      watchWorkspaceCreation: lifecycleSnapshot.watchWorkspaceCreation,
      snapshot: lifecycleSnapshot.current,
      subscribe: lifecycleSnapshot.subscribe,
      hookEnded: lifecycleSnapshot.hookEnded,
      due: lifecycleSnapshot.due,
      exitObserved: reportExit,
    },
    // A pane's first size, as the arrangement counts it: its tile in its
    // team's frame — open on the stage or not — at the stage as last
    // measured. Asked again on each move of a fact it waits on: the
    // window's phase and the shell laid by it, the stage's measure, and the
    // machine's snapshot — heard after it took the display's cell too.
    firstSize: {
      ask: (ws, pane) => arrangementTile(tileAskFor(ws, pane)),
      key: (ws, pane) => firstSizeKey(ws, deckStore.getSnapshot().viewByWs[ws.id], pane.team.teamId, stageMeasure.current(), sizeMoves.current()),
      claimed: () => terminals.claimed().then(() => {}),
      subscribe(listener) {
        const stops = [
          windowPhase.subscribe(listener),
          stageMeasure.subscribe(listener),
          arrangementFeed.subscribe(listener),
        ];
        return () => {
          for (const stop of stops) stop();
        };
      },
    },
  });
  // What the lifecycle says about KeepDeck's work as a whole — it lost its
  // sessions, it stopped — told once each.
  const standing = createStandingAnnouncer((fact) => notify({ ...standingNotice(fact), severity: "warning", source: { type: "app" } }));
  // The page's connection to the machine: subscribe, then — once the deck
  // has loaded — the handshake that lowers the barrier.
  const lifecycleConnection = connectLifecycle({
    page,
    history: journalPersistence.read,
    migrate: deckPersistence.migrate,
    park: deckPersistence.park,
    ports: {
      subscribe: subscribeLifecycle,
      handshake: (deck, load, starts, bindings) => bootHandshake(page, deck, load, starts, bindings),
      sendStartFacts: facts => sendStartFacts(page, facts),
    },
    snapshot: lifecycleSnapshot,
    loaded: () => {
      const load = deckPersistence.getSnapshot().load;
      return load === null ? null : { workspaces: deckStore.getSnapshot().workspaces, load, legacy: deckPersistence.legacy() };
    },
    subscribeLoaded: deckPersistence.subscribe,
    starts: orchestrator.startFacts,
    booted: deckPersistence.connected,
    stopped: () => standing.stopped(),
    warn: (message) => log.warn("web:lifecycle", message),
  });
  const stopSeats = [
    deckStore.subscribe(seats.refresh), lifecycleSnapshot.subscribe(seats.refresh), subscribeSessions(seats.refresh),
    plugins.pluginHost.subscribe(seats.refresh), plugins.pluginHost.onBuiltinRevoked(seats.refresh),
  ];
  seats.refresh();
  const stopStanding = lifecycleSnapshot.subscribe(() => {
    const snapshot = lifecycleSnapshot.current();
    if (snapshot) standing.heard(snapshot);
  });
  // What was said about the deck's folders and workspaces stands only while
  // they do: an arming pass's refusals while a pane runs in the folder (the
  // lifecycle takes the plantings back with the last of them), a skills
  // stage's trims while the workspace lifetime it staged lives.
  const stopStandingWords = deckStore.subscribe(() => {
    const workspaces = deckStore.getSnapshot().workspaces;
    armRefusals.retain(paneFolders(workspaces));
    stagingTrims.keep(workspaces.map((ws) => ws.instance));
  });
  /** The checked directory and everyone who uses it, across projects. */
  async function previewTarget(workspace: WorkspaceRef, folderId: string, target: ExistingTeamTarget, team: TeamId | null = null): Promise<TeamTargetPreview> {
    const stale: TeamTargetPreview = { kind: "refused", refusal: { kind: "workspaceChanged" } };
    return withFolderFacts<TeamTargetPreview>(workspace, folderId, stale, async (read, current) => {
      const answer = await previewTeamTarget(read, team, target);
      return current() ? answer : stale;
    }, "all").catch(() => ({ kind: "usageUnknown", users: [] }));
  }

  const application = createApplicationController({
    openReview: reviews.open,
    registry,
    deck: deckStore,
    plugins,
    orchestrator,
    paneInputFocus,
    stage: stageActions,
    skills,
    mcpLibrary: mcp.library,
    activityOf: statusTracker.activityOf,
    reportedModelOf: (paneId, sessionId) => {
      const process = paneSessionState(paneId);
      return process.kind === "live" ? paneModels.last(paneId, process.session, sessionId) : undefined;
    },
    judgeSpawn: rolesSpawn,
    judgeControl: rolesControl,
    previewClose: previewIntent,
    models: modelCatalogs,
    roles: { catalog: getRoleCatalog, create: createRole },
    previewMcpTeam: (workspace, directory) => {
      const folders = workspace.folders ?? [{ id: "root", path: workspace.cwd }];
      const stale = { kind: "refused", refusal: { kind: "workspaceChanged" } } as const;
      return withFolderFacts<Awaited<ReturnType<typeof previewMcpTeam>>>(workspace, folders[0].id, stale, async (read, current) => {
        const answer = await previewMcpTeam(read, folders, workspace.worktreeBaseDir, directory);
        if (answer.kind === "ready" && answer.site.kind === "new") {
          // Other team starts advance the usage snapshot without changing this source.
          const live = findWorkspaceByRef(deckStore.getSnapshot().workspaces, workspace);
          return live && !live.archived && !lifecycleConnection.failed() &&
            live.folders === workspace.folders && live.cwd === workspace.cwd &&
            live.worktreeBaseDir === workspace.worktreeBaseDir ? answer : stale;
        }
        return current() ? answer : stale;
      }, "all").catch(() => ({ kind: "usageUnknown", users: [] }));
    },
  });
  const openReference = createReferenceOpener({ deck: deckStore, feed: tasks.access.feed, application });
  const pluginDeckBridge = createPluginDeckBridge(deckStore, plugins);
  const logger: HostLoggerPort = log;
  const clipboard: ClipboardPort = { writeText, readText, readImageTempPath };
  const shell: ShellPort = { openUrl, listApplications };
  const notificationPermission: NotificationPermissionPort = {
    askBannerPermission,
    bannerPermission,
  };
  const directoryProbe: DirectoryProbePort = { probeWorktree };
  const windowPointer: WindowPointerPort = { pointerInWindow, pointerOnWindow };
  let usageChannel: ReturnType<typeof createUsageChannel> | null = null;
  let statusChannel: ReturnType<typeof createAgentStatusChannel> | null = null;
  let companionHellos: ReturnType<typeof listenPaneCompanions> | null = null;
  let companionDeclines: ReturnType<typeof listenCompanionDeclines> | null = null;
  let paneUnbinds: ReturnType<typeof listenPaneUnbinds> | null = null;
  let noticeCarrier: ReturnType<typeof createNoticeCarrier> | null = null;
  let ipcHealth: ReturnType<typeof createIpcHealthLog> | null = null;
  let bannerClicks: ReturnType<typeof listenBannerClicks> | null = null;
  let disposed = false;

  return {
    downloads,
    plugins,
    spawnPlugins,
    deckStore,
    drags,
    deckPersistence: { ...deckPersistence, savedRevision: savedDeck.revision, subscribeSaved: savedDeck.subscribe },
    reviewVisibility: reviews.visibility,
    spawnContext,
    worktrees,
    skills,
    application,
    openReference,
    terminals,
    paneInputFocus,
    stageActions,
    hints,
    paneViewActions,
    stageGesture,
    windowPhase,
    stageMeasure,
    arrangementFeed,
    stageFrames,
    mcp: mcp.service,
    mcpLibrary: mcp.library,
    mail,
    paneUsage,
    statusTracker,
    sessionIndex,
    limits,
    modelCatalogs,
    usageFeed,
    streakFeed,
    usageRepair,
    logger,
    clipboard,
    shell,
    notificationPermission,
    directoryProbe,
    previewTeamTarget: previewTarget,
    async previewFolderChange(workspace: WorkspaceRef, from: ProjectFolder, path: string): Promise<FolderChange> {
      const stale: FolderChange = { kind: "refused", refusal: { kind: "workspaceChanged" } };
      return withFolderFacts<FolderChange>(workspace, from.id, stale, async (read, current) => {
        const answer = await previewFolderChange(read, from, path);
        return current() ? answer : stale;
      });
    },
    async folderUsage(workspace: WorkspaceRef, folderId: string): Promise<FolderUsage> {
      const unknown: FolderUsage = { kind: "unknown", users: [] };
      return withFolderFacts<FolderUsage>(workspace, folderId, unknown, async (read, current) => {
        const answer = await readFolderUsage(read);
        return current() ? answer : unknown;
      }).catch(() => unknown);
    },
    windowPointer,
    /** Start the runtime on `page`: the document whose cascade holds the
     *  stage's chrome, and whose shell the window's phase lays. */
    start(page: Document) {
      if (disposed) return;
      windowPhase.start(page);
      void terminals.claim();
      arrangementFeed.start();
      // The stage's chrome, as the page's styles hold it, measured once per
      // page life: the arrangement lays every frame from it. Unread, the log
      // says which number, nothing is fed, and nothing waits for it.
      arrangementFeed.chrome(probeChrome(page));
      // The deck's members, once the window's terminals are claimed — the
      // display told the machine its cell inside the claim, so the cell is
      // the machine's before any member — and the deck has loaded.
      void terminals
        .claimed()
        .then(() => deckLoaded)
        .then((load) => arrangementFeed.members(load));
      stageFrames.start();
      // The binding lane first, and the usage channel over it: the tails lane
      // follows the bindings this one ACCEPTED rather than judging the same
      // event a second time. The verdict pins a generation to a process, so
      // asking it twice would tell the second asker the first had bound.
      if (sessionBinding === null) {
        sessionBinding = createSessionBinding(deckStore, lifecycle, attribution);
        // A binding is the app learning that a session now EXISTS, so the
        // index's last walk is behind its store from this moment. Widely,
        // not per agent: the accepted binding does not carry one, and a
        // needless extra sweep is the cheap side of this trade.
        sessionBinding.subscribe(roleDelivery.bound);
        sessionBinding.subscribe(reviewInbox.refresh);
        sessionBinding.subscribe(() => sessionIndex.invalidate());
        // The run-state owner waits on a continued pane's binding.
        sessionBinding.subscribe((bound) => {
          for (const listener of [...bindingListeners]) listener(bound);
        });
      }
      const bindings = sessionBinding;
      // Before the usage channel, which has the limits heard: a notice with no
      // one to take it would wait to be asked for again.
      noticeCarrier ??= createNoticeCarrier({
        limits: { onAsk: limits.onAsk, announced: limitsAnnounced },
        usage: {
          onAsk: usageLedger.onAsk,
          // Not before there is a channel for what is asked then.
          listens: () => usageLedger.init().then(usagePageListens),
          awardsShown: usageAwardsShown,
          digestShown: usageDigestShown,
        },
        settings: { ready: initSettings, get: getSettings, subscribe: subscribeSettings },
        notify,
      });
      usageChannel ??= createUsageChannel(
        deckStore,
        plugins.pluginRegistries.agents,
        paneUsage,
        paneModels,
        attribution,
        bindings,
        { feed: limits, intake: limitsIntake },
        roleDelivery.measured,
      );
      // The lanes that speak of a live process ask the session table.
      const processOf = (paneId: string) => paneSessionState(paneId).kind;
      // Before the lanes that read it act on a hello: which source states a
      // pane's facts is decided per process, and the ledger is attribution's.
      companionHellos ??= listenPaneCompanions(attribution, processOf);
      // A companion that took the doorbell and could not start the turn:
      // mail nudges that pane again, the way its agent still takes.
      companionDeclines ??= listenCompanionDeclines(attribution, processOf, (paneId, wake) =>
        mail.wakeDeclined(paneId, wake),
      );
      paneUnbinds ??= listenPaneUnbinds(deckStore, attribution, lifecycle, processOf);
      statusChannel ??= createAgentStatusChannel(
        deckStore,
        plugins.pluginRegistries.agents,
        statusTracker,
        {
          subscribe: subscribeSessions,
          paneOf: paneOfSession,
          onSessionBegan,
          onBound,
          state: paneSessionState,
          canReport: paneReports,
        },
        attribution,
        { subscribe: subscribePaneEntries },
        mail.answerAsk,
        mail.expectAsk,
        terminals,
        roleDelivery.compacted,
      );
      ipcHealth ??= createIpcHealthLog({
        pendingCallbacks: pendingIpcCallbacks,
        uptimeSeconds: () => performance.now() / 1000,
        info: (message) => log.info("web:ipc", message),
      });
      void modelCatalogs.start();
      usageRepair.start();
      usageReadings.start();
      bannerClicks ??= listenBannerClicks(notificationCenter, application);
      reviews.start();
      reviewInbox.start();
      application.start();
    },
    dispose() {
      if (disposed) return;
      disposed = true;
      bannerClicks?.dispose();
      reviewInbox.dispose();
      reviews.dispose();
      application.dispose();
      terminals.dispose();
      stageActions.dispose();
      deckWrites.dispose();
      hints.dispose();
      stageGesture.dispose();
      stageFrames.dispose();
      arrangementFeed.dispose();
      windowPhase.dispose();
      sessionIndex.dispose();
      paneInputFocus.dispose();
      noticeCarrier?.dispose();
      ipcHealth?.dispose();
      usageChannel?.dispose();
      modelCatalogs.dispose();
      usageRepair.dispose();
      usageReadings.dispose();
      statusChannel?.dispose();
      companionHellos?.dispose();
      companionDeclines?.dispose();
      paneUnbinds?.dispose();
      fileAccess.dispose();
      pluginDeckBridge.dispose();
      for (const stop of stopSeats) stop();
      seats.dispose();
      stopStanding();
      stopStandingWords();
      lifecycleConnection.dispose();
      orchestrator.startFacts.dispose();
      sizeMoves.dispose();
      planInputs.dispose();
      deckOwner.dispose();
      savedDeck.dispose();
      mail.dispose();
      disposeArtifactCommands?.();
      for (const stop of stopArtifactWiring) stop();
      // NO final disable: this runs from `beforeunload`, which fires on
      // every window reload — the display server outlives the page and
      // dies with the process.
      artifactsPolicy.dispose();
      tasks.dispose();
      mcp.dispose();
      journalPersistence.dispose();
      sessionBinding?.dispose();
      deckPersistence.dispose();
      stopDragCancel();
    },
    orchestrator,
    /** The boards as the page holds them, and the doors a person's
     * surfaces ask them through — one object for the page's life, so a
     * surface's effects over it run once. */
    tasks: tasks.access,
    // The "+ Team" and "Add member" doors as one owner: what a confirmed
    // dialog does, with the orchestrator's landings behind it.
    agentDoors: createAgentDoors({
      orchestrator,
      deck: {
        workspaces: () => deckStore.getSnapshot().workspaces,
        rememberModel: createDeckActions(deckStore).rememberModel,
      },
      stage: stageActions,
      previewTeamTarget: previewTarget,
    }),
    fileOpen,
  };
}

export type AppRuntime = ReturnType<typeof createAppRuntime>;
