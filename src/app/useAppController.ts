import {
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { intentOutcomeText } from "../presentation/lifecycleWords";
import { useAgentDialog } from "./useAgentDialog";
import { useAppAlerts } from "./useAppAlerts";
import { useAgentRunView } from "./useAgentRunView";
import { useAgents } from "./useAgents";
import { useArrangementSnapshot } from "./useArrangementSnapshot";
import type { AppRuntime } from "./runtime";
import { useAppCloseFlow, useApplicationUiBinding } from "./useApplicationUi";
import { useContributions, useInstalledPlugins, unavailableAgentReasons } from "../plugins";
import { dockCloseFailure, type DockControls } from "../presentation/dock";
import { useDockRequest, useDockWindow } from "./useDockWindow";
import { useDeck } from "./useDeck";
import { useDragDrop } from "./useDragDrop";
import { useGitHead } from "./useGitHead";
import { useMenuHotkeys } from "./useMenuHotkeys";
import { useModalRouter } from "./useModalRouter";
import { useStatsSessions } from "./useStatsSessions";
import { useStatsView } from "./useStatsView";
import { markNotificationsReadWhere, setSourceVisibilityProbe } from "./notificationCenter";
import { useBoardFolds } from "./tasks/useBoardFolds";
import { useRecentTasks } from "./tasks/useRecentTasks";
import { useGoTo } from "./useGoTo";
import { useBoardSeen } from "./tasks/useBoardSeen";
import { useActivityNotifications } from "./useActivityNotifications";
import { useUnconnectedLaunchNotifications } from "./useUnconnectedLaunchNotifications";
import { usePaneActivities } from "./usePaneActivities";
import { paneYoloReader } from "./usePaneRunsYolo";
import { workspaceForNotification } from "./notificationNavigation";
import { usePaneDrag } from "./usePaneDrag";
import { usePersistence } from "./usePersistence";
import { useBrowserSharedSeam } from "./useSessionsBrowser";
import { useSettings } from "./useSettings";
import { useSpawnContext } from "./useSpawnContext";
import { suspendResultText } from "../presentation/suspendWords";
import { useUpdate } from "./useUpdate";
import { toWorkspaceSnapshot } from "./pluginSnapshots";
import { DEFAULT_SETTINGS } from "../domain/settings";
import { artifactsDoorOpen } from "./artifacts/door";
import { tasksDoorsOf } from "./tasks/tasksDoors";
import {
  closeHotkeyTarget,
  findTeam,
  findWorkspace,
  findWorkspaceByRef,
  paneHasProcess,
  openTeamOf,
  stagePanes,
  visibleWorkspaces,
  WORKSPACE_GONE_MESSAGE,
  type Workspace,
  type WorkspacePlace,
} from "../domain/deck";
import type { SessionRecord } from "../domain/journal";
import type { WorkspaceRef } from "../domain/workspaceInstance";
import type { AppInfo } from "../ipc/app";
import { previewIntent } from "../ipc/lifecycle";
import { readAppInfo } from "./appInfo";
import { type DockDisplay, layering, statsDeepLinkOnScreen, tasksBoardOnScreen } from "../presentation/layering";
import type { ShapeAsk } from "../presentation/stage/afterShape";
import { maximizeHotkeyTarget, paneHotkeyTarget } from "../presentation/stage/hotkeyTargets";
import { paneInFront, resolveSelectedPaneId } from "../presentation/stage/onStage";
import { overlayOwners, subscribeOverlayCover } from "./overlayCover";
import { log } from "../ipc/log";
import { pluginCrashes, subscribePluginCrashes } from "./pluginHealth";
import { addTeamDoorOpen, bellDoorOpen, dockDoorOpen, memberDoor } from "./doors";
import { BAR_WORDS, type BarLevel } from "../presentation/barView";
import type { PlaceStart } from "../presentation/newTeamPlace";
import { changeDirectoryRefusal } from "../presentation/teamMenuView";
import { agentMark, type MarkOf } from "../presentation/agentMark";
import { layoutMark, WORKSPACE_WORDS, type WorkspaceCrumbView } from "../presentation/workspaceCrumbView";
import { stripView } from "../presentation/stripView";
import type { NeedsYouRow } from "../presentation/needsYouView";
import { useNeedsYouRows } from "./useNeedsYouRows";
import { teamBranchOf, teamHead } from "../presentation/teamCardView";
import { teamMenuView, teamShapeOf } from "../presentation/teamMenuView";
import { pickFolder } from "../ipc/dialogs";
import { useWelcomeFlow } from "./useWelcomeFlow";
import { useArchiveFlow } from "./useArchiveFlow";
import { useTeamSuspendFlow } from "./useTeamSuspendFlow";
import { deckPresence } from "../presentation/deckPresence";
import { errorMessage } from "@keepdeck/plugin-api";

/** The recorded sessions of a workspace with none: one array, whoever reads it. */
const NO_RECORDS: readonly SessionRecord[] = [];

/** Shell/application wiring kept separate from the rendered app tree. */
export function useAppController(runtime: AppRuntime) {
  const { pluginRegistries, pluginHost } =
    runtime.plugins;
  const [info, setInfo] = useState<AppInfo | null>(null);
  const updateState = useUpdate();
  useEffect(() => {
    readAppInfo()
      .then(setInfo)
      .catch((e) => {
        log.warn("web:app", `app_info failed: ${errorMessage(e)}`);
        setInfo(null);
      });
  }, []);
  const deck = useDeck(runtime.deckStore);
  // The arrangement machine's last snapshot: each team's shape, which a
  // team's ⋯ offers the shape's lines by.
  const arrangement = useArrangementSnapshot(runtime.arrangementFeed);
  const paneViewActions = runtime.paneViewActions;
  const { agents, loading: agentsLoading } = useAgents();
  const installedPlugins = useInstalledPlugins(pluginHost);
  const unavailableReasons = useMemo(
    () => unavailableAgentReasons(installedPlugins),
    [installedPlugins],
  );
  const settings = useSettings();
  const { restoring, waitingForHost, frozen } = usePersistence(runtime.deckPersistence);
  const [frozenAck, setFrozenAck] = useState(false);
  const spawnCtx = useSpawnContext(runtime.spawnContext);
  const orchestrator = runtime.orchestrator;
  const runView = useAgentRunView(orchestrator);
  // One subscription for the whole app; what the activity MEANS is each
  // view's.
  const paneActivities = usePaneActivities(runtime.statusTracker);
  /** What each agent's dot shows — the strip, the team cards and Go to alike.
   * Where an agent stands is read as it is now: the orchestrator publishes
   * on every change of it, and `useAgentRunView` above hears that. */
  const markOf: MarkOf = (paneId) => agentMark(orchestrator.reachOf(paneId), paneActivities.get(paneId));
  const browserShared = useBrowserSharedSeam();
  const specByPane = runView.specs;
  const failedPanes = runView.planFailed;
  const usageLiveAgents = useMemo(() => {
    const ids = new Set<string>();
    for (const ws of deck.workspaces) {
      for (const pane of ws.panes) {
        if (!paneHasProcess(ws, pane)) continue;
        ids.add(pane.agentType);
      }
    }
    return ids;
  }, [deck.workspaces]);
  const gitHeads = useGitHead(deck);
  const [creating, setCreating] = useState(false);
  // No workspace: the welcome screen, whose folder picker the New
  // Workspace command opens too.
  const welcome = useWelcomeFlow(pickFolder);
  const presence = deckPresence(deck.workspaces, creating, welcome.state.step.kind === "confirm");
  const welcomeEntry = presence.newWorkspace === "welcome";
  useLayoutEffect(() => {
    if (welcomeEntry) setCreating(false);
  }, [welcomeEntry]);
  // The workspaces a person navigates and is called back to — every one
  // not archived. Identity and retention keep reading `deck.workspaces`.
  const shownWorkspaces = useMemo(() => visibleWorkspaces(deck.workspaces), [deck.workspaces]);
  /** New Workspace (⌘N, the strip's «+»): the form over the deck, or — with
   * no workspace yet — the welcome screen's folder picker. */
  const newWorkspace = () => {
    if (welcomeEntry) {
      welcome.openFolder();
    } else {
      welcome.reset();
      setCreating(true);
    }
  };
  const active = findWorkspace(deck.workspaces, deck.activeId) ?? null;
  const { error, alertSeq, pushAlert, pushReviewAlert, dismissAlert } = useAppAlerts(active, runtime.reviewVisibility);
  const runsYolo = useMemo(() => paneYoloReader(runtime.statusTracker, orchestrator), [runtime.statusTracker, orchestrator]);
  const agentFlow = useAgentDialog(deck, agents, {
    onResumeFailed: (message) =>
      pushAlert("Could not resume the session", message),
    onForkFailed: (message) => pushAlert("Could not fork the session", message),
    onCreateFailed: (message) => pushAlert("Could not add the agent", message),
    onTeamFailed: (message) => pushAlert("Could not start the team", message),
    onPlaceFailed: (message) => pushAlert("Could not change the working directory", message),
  }, runView.blocked, runtime.agentDoors, runtime.sessionIndex.storeId, runsYolo, runtime.modelCatalogs);
  const closeFlow = useAppCloseFlow(runtime, deck, runView.blocked, pushAlert);
  const archiveFlow = useArchiveFlow({
    workspaces: deck.workspaces,
    preview: previewIntent,
    archive: orchestrator.archive,
    onRefused: pushAlert,
  });
  const teamSuspendFlow = useTeamSuspendFlow({
    workspaces: deck.workspaces,
    agents,
    activities: paneActivities,
    teamActs: orchestrator.teamActs,
    suspendTeam: orchestrator.suspendTeam,
    onRefused: (message) => pushAlert("Can't suspend the team", message),
  });
  /** A rename asked for from a mark's menu, for the crumb to start — the
   * workspace it names, until the crumb has taken it. */
  const [renameAsk, setRenameAsk] = useState<string | null>(null);
  const transactions = [
    agentFlow.dialog,
    // The question about sharing a folder in use is a
    // transaction like any other: it holds the keyboard and blocks the
    // settings layer while it stands.
    agentFlow.sharedAsk,
    closeFlow.closing,
    archiveFlow.confirming,
    teamSuspendFlow.confirming,
    error,
    frozen && !frozenAck ? frozen : null,
  ];
  const dialogOpen = transactions.some((t) => t !== null);
  /** The dialog layer (settings / statistics / skills) has one owner: its
   * flags, gate and open/close/retarget verbs all live in the router. */
  const modal = useModalRouter({ transactionOpen: dialogOpen });
  const tasksDoors = tasksDoorsOf(modal, deck, runtime.application);
  const statsView = useStatsView();
  const canOpenDialog = modal.canOpenDialog;
  useApplicationUiBinding(runtime.application, {
    agents,
    openSettings: modal.openSettings,
    openStats: modal.openStats,
    selectWeek: statsView.selectWeek,
    canOpenDialog,
    showReview: modal.showReview,
    canOpenTasks: modal.canOpenTasks,
    openTasks: modal.openTasks,
    pushAlert,
    requestCloseAgent: closeFlow.requestCloseAgent,
    requestSuspendTeam: teamSuspendFlow.request,
    requestDisbandTeam: closeFlow.requestDisbandTeam,
    setCreating,
  });
  const pluginDockTabs = useContributions(pluginRegistries.views);
  const pluginTopBarActions = useContributions(pluginRegistries.topBarActions);
  const crashes = useSyncExternalStore(subscribePluginCrashes, pluginCrashes);
  // A plugin's full-window peek, by the plugin's own word (`ui.setOverlayCovers`).
  const covers = useSyncExternalStore(subscribeOverlayCover, overlayOwners);
  const focusDroppedPane = (paneId: string) =>
    deck.selectPane(deck.activeId, paneId);
  useDragDrop(focusDroppedPane);
  usePaneDrag(focusDroppedPane);
  const activeView = deck.viewOf(deck.activeId);
  const dockWindow = useDockWindow(pluginDockTabs.length ? active?.instance : undefined, covers.length > 0,
    (empty) => {
      const failure = dockCloseFailure(empty);
      pushAlert(failure.title, failure.message);
    });
  const dockRequest = useDockRequest(runtime.plugins, dockWindow, active?.instance, runtime.application.selectWorkspace);
  const showForm = presence.formOpen || modal.workspaceCreationOpen;
  const closeWorkspaceForm = () => setCreating(false);
  const canCancelWorkspaceForm = modal.workspaceCreationOpen ? modal.canCloseDialog : canOpenDialog;
  const cancelWorkspaceForm = modal.workspaceCreationOpen ? modal.cancelWorkspaceCreation : closeWorkspaceForm;
  const workspaceForm = showForm ? {
    focusName: modal.workspaceCreationOpen,
    onCreated: modal.workspaceCreationOpen ? modal.finishInWorkspaces : closeWorkspaceForm,
    onCancel: canCancelWorkspaceForm ? cancelWorkspaceForm : undefined,
  } : null;
  // Resolved over the stage's slice: a highlight is only ever on a pane of
  // the open team.
  const selectedPaneId =
    (active && resolveSelectedPaneId(stagePanes(active, activeView), activeView)) ?? null;
  const [dock, setDock] = useState<DockDisplay>("hidden");
  const owner = runtime.plugins.pluginViews;
  useLayoutEffect(() => {
    if (!active) owner.present(null);
  }, [active, owner]);
  const tools = useRef<DockControls>(null);
  const activeCount = active?.panes.length ?? 0;
  // The team in front of the person, or none at the team cards.
  const openTeam = active ? openTeamOf(active, activeView) : undefined;
  const openTeamId = openTeam?.id ?? null;
  const boardFolds = useBoardFolds(deck, active?.id ?? null);
  const recentTasks = useRecentTasks(deck, active?.id ?? null);
  // What is painted over what — decided once, in `layering`, for the render
  // and for the notification probe alike. The z-order reasoning lives there.
  const windows = layering({
    formOpen: showForm,
    dialogOpen,
    anyDialogOpen: modal.anyDialogOpen,
    statsOpen: modal.statsOpen,
    statsTab: modal.statsTab,
    tasksOpen: modal.tasksOpen,
    dock,
    overlayOwners: covers,
  });
  const dockTabs = useMemo(() => active && ({
    owner,
    previewOwner: windows.previewOwner,
    contributions: pluginDockTabs,
    onOpenPreview: dockWindow.requestPreview,
    crashes,
    instance: active.instance,
    snapshot: () => toWorkspaceSnapshot(active),
    selectedPaneId,
    openTeamId,
  }), [owner, windows.previewOwner, active, pluginDockTabs, dockWindow.requestPreview, crashes, selectedPaneId, openTeamId]);
  const goTo = useGoTo({ deck, teamActs: orchestrator.teamActs, requestSuspendTeam: teamSuspendFlow.request, runningTeams: runView.runningTeams, openTeamId, markOf, modal, blocked: windows.modal, doors: runtime.application, pushAlert });
  // The one door to another member, for the bar, ⌘T and the cards alike.
  const openMemberDoor = (ws: Workspace, teamId: string) =>
    memberDoor(ws, teamId, orchestrator.teamActs(ws.id, teamId)?.gates ?? null, windows.modal);
  const barMemberDoor = active && openTeam ? openMemberDoor(active, openTeam.id) : null;
  const canAddMember = barMemberDoor?.open ?? false;
  const canAddTeam = !!active && addTeamDoorOpen(active) && !windows.modal;
  // The probe reads the LAST RENDER's decision, not a copy of its inputs:
  // `windows` rides the ref whole, so a layer the render learns about is a
  // layer the probe knows about, with nothing to keep in step by hand.
  const visibilityRef = useRef({
    activeId: deck.activeId,
    workspaces: deck.workspaces,
    viewByWs: deck.viewByWs,
    windows,
  });
  visibilityRef.current = {
    activeId: deck.activeId,
    workspaces: deck.workspaces,
    viewByWs: deck.viewByWs,
    windows,
  };
  useEffect(() => {
    setSourceVisibilityProbe((source) => {
      if (source.type === "stats") {
        // The Stats dialog counts as "on screen" for its own deep links —
        // no OS banner while the user is looking at the tab that just lit
        // up — unless a confirm dialog is painted over it.
        return statsDeepLinkOnScreen(visibilityRef.current.windows.stats, source.tab);
      }
      if (source.type === "tasks") {
        // The Tasks dialog open on that workspace's boards: the move
        // happened in front of the person, and lands already read.
        // tasksBoardOnScreen matches the id; the LIFETIME (id + instance)
        // is the resolve below — dropping it would let a dead workspace's
        // event land read under its successor.
        const now = visibilityRef.current;
        return (
          tasksBoardOnScreen(now.windows.tasks, source.workspace.id, now.activeId) &&
          workspaceForNotification(now.workspaces, source.workspace) !== null
        );
      }
      if (source.type !== "pane") return false;
      const now = visibilityRef.current;
      if (
        now.windows.modal ||
        now.windows.dockCovers ||
        source.workspace.id !== now.activeId
      ) {
        return false;
      }
      const ws = workspaceForNotification(now.workspaces, source.workspace);
      if (!ws) return false;
      // On screen = the workspace is active AND its team is the open one AND
      // the pane is on that team's grid: the slice is empty for a team that
      // is not open, so a pane there is never "in front of the person".
      return paneInFront(ws, now.viewByWs[source.workspace.id], source.paneId);
    });
    return () => setSourceVisibilityProbe(null);
  }, []);
  useBoardSeen(
    active && tasksBoardOnScreen(windows.tasks, active.id, deck.activeId) ? active : null,
    markNotificationsReadWhere,
  );
  // Announce the transitions worth leaving the app for: needs-you, finished,
  // failed.
  // Neither speaks for an archived workspace: nothing there is the person's
  // to answer until it is restored.
  useActivityNotifications(shownWorkspaces, agents);
  // And the launch that left an agent unable to report at all.
  useUnconnectedLaunchNotifications(shownWorkspaces, agents);
  const needsYou = {
    rows: useNeedsYouRows(runtime.tasks.feed, shownWorkspaces, paneActivities, agents),
    onOpen: (row: NeedsYouRow) =>
      runtime.application.showPane(row.wsId, row.paneId),
  };
  const ready = !restoring && !waitingForHost && !!spawnCtx && !!settings;
  useMenuHotkeys(ready ? {
    toggleTools: () => tools.current?.shortcut(),
    toggleToolsPin: () => tools.current?.pin(),
    openTasks: tasksDoors.open,
    newWorkspace: () => {
      if (windows.modal) return;
      newWorkspace();
    },
    newAgent: () => {
      // What "new" means: a member on the open team, or a new team at the
      // team cards.
      if (!active) return;
      if (openTeam) {
        // The door's refusal is said here too: a chord that silently does
        // nothing reads as a broken key.
        if (canAddMember) void agentFlow.openFor(active, { kind: "member", teamId: openTeam.id });
        else if (barMemberDoor?.refusal) pushAlert(BAR_WORDS.addMemberRefused, barMemberDoor.refusal);
      } else if (canAddTeam) {
        void agentFlow.openFor(active, { kind: "new-team" });
      }
    },
    closeAgent: () => {
      if (windows.modal) return;
      const target = closeHotkeyTarget(
        deck.workspaces,
        deck.activeId,
        paneHotkeyTarget(deck.workspaces, deck.activeId, deck.viewByWs, agents),
      );
      if (!target) return;
      if (target.kind === "workspace")
        closeFlow.requestCloseWorkspace(target.wsId);
      else
        closeFlow.requestCloseAgent(target.wsId, target.paneId, target.label);
    },
    suspendAgent: () => {
      if (windows.modal) return;
      const target = paneHotkeyTarget(
        deck.workspaces,
        deck.activeId,
        deck.viewByWs,
        agents,
      );
      if (!target) return;
      void orchestrator.suspend(target.wsId, target.paneId).then((result) => {
        const why = suspendResultText(result, target.label);
        if (why !== null) pushAlert("Can't suspend this agent", why);
      });
    },
    // The agent a chord acts on, minimized by the one door every minimize
    // goes through — the application's to ask.
    minimizeAgent: () => {
      if (windows.modal) return;
      runtime.application.minimizeAgent();
    },
    toggleMaximize: () => {
      if (windows.modal) return;
      const target = maximizeHotkeyTarget(
        deck.workspaces,
        deck.activeId,
        deck.viewByWs,
      );
      if (target) paneViewActions.toggleMaximize(target.wsId, target.paneId);
    },
    openSettings: () => void modal.openSettings(),
  } : null);
  const handleSelectWorkspace = (id: string) => {
    runtime.application.selectWorkspace(id);
  };
  const statsSessions = useStatsSessions({
    storeId: runtime.sessionIndex.storeId,
    workspaces: deck.workspaces,
    blocked: runView.blocked,
    closeStats: modal.closeStats,
    showPane: runtime.application.showPane,
  });
  /** A team row of the slid-open strip: that team, in its workspace. */
  const handleEnterTeam = runtime.application.activateTeam;
  const notificationPrefs =
    settings?.notifications ?? DEFAULT_SETTINGS.notifications;
  const showBell = bellDoorOpen(notificationPrefs);
  const openNotification = runtime.application.openNotification;
  const handleCreateWorkspace = runtime.application.createWorkspace;
  const strip = stripView(deck.workspaces, markOf, deck.activeId, deck.viewByWs);
  /** A card's "Add member": the same door as the bar's and ⌘T's. */
  const addTeamMember = (wsId: string, teamId: string) => {
    const ws = findWorkspace(deck.workspaces, wsId);
    if (ws && openMemberDoor(ws, teamId).open) void agentFlow.openFor(ws, { kind: "member", teamId });
  };
  /** A card's or the crumb's "Change working directory…". */
  const changeTeamDirectory = (wsId: string, teamId: string) => {
    const ws = findWorkspace(deck.workspaces, wsId);
    if (ws) void agentFlow.openFor(ws, { kind: "team-place", teamId });
  };
  /** The bar's crumb for the workspace on screen: its name and its menu. */
  const shownWs = strip.active;
  const workspaceCrumb: WorkspaceCrumbView | null = shownWs && {
    view: shownWs,
    onRename: async (name, from) => {
      const ws = findWorkspace(deck.workspaces, shownWs.id);
      if (!ws) return;
      const why = intentOutcomeText(await orchestrator.updateWorkspace({ ...ws, name: from }, { name }));
      if (why !== null) pushAlert(WORKSPACE_WORDS.renameFailed, why);
    },
    onMove: (place: WorkspacePlace) => deck.moveWorkspace(shownWs.id, place),
    onArchive: () => archiveFlow.request(shownWs.id),
    onSettings: () => modal.openWorkspaces(shownWs.id),
    onClose: () => closeFlow.requestCloseWorkspace(shownWs.id),
    renameAsked: renameAsk === shownWs.id,
    onRenameAsked: () => setRenameAsk(null),
    // Inside a team the name is the way back up to the cards.
    onUp: openTeam ? () => void runtime.stageActions.leaveTeam(shownWs.id) : null,
  };

  if (!ready) {
    return { ready: false as const, waitingForHost };
  }
  /** The open team's shape, as the arrangement's snapshot says it. */
  const openShape = openTeam ? teamShapeOf(arrangement, openTeam.id) : null;
  /** The bar's level, composed HERE like every other door: whether a
   * control exists is a policy about the app's state, and the bar's whole
   * say in it is a null check. */
  const barLevel: BarLevel =
    active && openTeam
      ? {
          kind: "team",
          teamId: openTeam.id,
          name: openTeam.name,
          mark: layoutMark(openShape),
          branch: teamBranchOf(openTeam, teamHead(openTeam, gitHeads)),
          canAddMember,
          addMemberTitle: barMemberDoor?.refusal ?? BAR_WORDS.addMemberLabel,
          onAddMember: () => {
            if (canAddMember) void agentFlow.openFor(active, { kind: "member", teamId: openTeam.id });
          },
          // The card's very lines, through the same doors the card's take.
          menu: teamMenuView(
            active,
            openTeam,
            orchestrator.teamActs(active.id, openTeam.id),
            "crumb",
            openShape,
          ),
          onRename: (name: string) => deck.renameTeam(active.id, openTeam.id, name),
          onChangeDirectory: () => changeTeamDirectory(active.id, openTeam.id),
          onResume: () => runtime.application.resumeTeam(active.id, openTeam.id),
          onSuspend: () => teamSuspendFlow.request(active.id, openTeam.id),
          onDisband: () => closeFlow.requestDisbandTeam(active.id, openTeam.id),
          onRetry: () => runtime.application.retryProvisioning(active.id, openTeam.id),
          onShape: (ask: ShapeAsk) => void paneViewActions.shapeTeam(active.id, openTeam.id, ask),
        }
      : {
          kind: "teams",
          onAddTeam:
            active && canAddTeam ? () => void agentFlow.openFor(active, { kind: "new-team" }) : null,
        };
  return {
    ready: true as const,
    active,
    activeCount,
    activeView,
    agentFlow,
    agents,
    agentsLoading,
    alertSeq,
    arrangement,
    barLevel,
    canOpenDialog,
    closeFlow,
    archiveFlow,
    teamSuspendFlow,
    /** The hint over the deck: the plaque's Undo, the stage's writer's. */
    hintHost: {
      onUndo: runtime.stageActions.undoPlaque,
    },
    /** A mark's right-click menu: the crumb's acts, for any workspace in
     * the strip — a rename goes to the crumb, where the name is. */
    markActs: {
      rename: (wsId: string) => {
        deck.selectWorkspace(wsId);
        setRenameAsk(wsId);
      },
      settings: (wsId: string) => modal.openWorkspaces(wsId),
      archive: archiveFlow.request,
      close: closeFlow.requestCloseWorkspace,
    },
    /** The Workspaces window: the router's dialog, and the acts its page
     * hands back to the flows that own them. */
    workspacesWindow: {
      open: modal.workspacesOpen,
      focus: modal.workspacesFocus,
      onFocus: modal.focusWorkspace,
      onClose: modal.closeWorkspaces,
      creationOpen: modal.workspaceCreationOpen,
      onNewProject: modal.openWorkspaceCreation,
      /** The strip foot's door: the window, on the archived workspace most
       * recently put away. */
      openArchived: () => {
        const latest = [...deck.workspaces]
          .filter((ws) => ws.archived !== undefined)
          .sort((a, b) => (Date.parse(b.archived?.at ?? "") || 0) - (Date.parse(a.archived?.at ?? "") || 0))[0];
        modal.openWorkspaces(latest?.id ?? null);
      },
      onRestore: runtime.application.restoreWorkspace,
      onArchive: archiveFlow.request,
      onCloseWorkspace: closeFlow.requestCloseWorkspace,
      /** The page's edits — one transition, the domain's answer handed back
       * so the page can say why one was refused. */
      /** A checkout nobody holds, removed by one operation of the machine. */
      onRemoveWorktree: orchestrator.removeUnheld,
      /** The "+ Team" of a folder or a worktree: the form over the window,
       * which stays on that row until the team is made. Then the window goes
       * and the team's workspace comes on screen. */
      onNewTeam: (workspace: WorkspaceRef, start: PlaceStart) => {
        const ws = findWorkspaceByRef(deck.workspaces, workspace);
        if (!ws || ws.archived) return;
        void agentFlow.openFor(ws, {
          kind: "new-team",
          start,
          onMade: () => {
            modal.finishInWorkspaces();
            runtime.application.selectWorkspace(ws.id);
          },
        });
      },
      teamFormOpen: agentFlow.dialog !== null,
      /** "Change working directory…" of a team's row: the same form as the
       * card's, over the window. The project on screen stays there. Answers why
       * it did not open, or null. */
      onChangeTeamDirectory: (workspace: WorkspaceRef, teamId: string, onDone: (watched: boolean) => void): string | null => {
        const ws = findWorkspaceByRef(deck.workspaces, workspace);
        const team = ws && !ws.archived ? findTeam(ws, teamId) : undefined;
        if (!ws || !team) return WORKSPACE_GONE_MESSAGE;
        const refusal = changeDirectoryRefusal(team, orchestrator.teamActs(ws.id, teamId)?.gates ?? null);
        if (refusal === null) void agentFlow.openFor(ws, { kind: "team-place", teamId, onDone });
        return refusal;
      },
      /** A worktree's team, from its row: the window let go, the team
       * open, its workspace on screen — as any team is activated. */
      onOpenTeam: (wsId: string, teamId: string) => {
        const ws = findWorkspace(deck.workspaces, wsId);
        if (!ws || ws.archived) return;
        modal.closeWorkspaces();
        runtime.application.activateTeam(wsId, teamId);
      },
      onUpdate: orchestrator.updateWorkspace,
    },
    deck,
    dismissAlert,
    setDock,
    dockBlocked: windows.modal,
    dockWindow,
    dockTabs,
    tools,
    dockRequest,
    error,
    failedPanes,
    frozen,
    frozenAck,
    gitHeads,
    goTo,
    handleCreateWorkspace,
    handleSelectWorkspace,
    handleEnterTeam,
    info,
    openNotification,
    needsYou,
    orchestrator,
    paneViewActions,
    pluginDockTabs,
    pluginTopBarActions,
    pushAlert,
    strip,
    markOf,
    workspaceCrumb,
    addTeamMember,
    changeTeamDirectory,
    runView,
    browserShared,
    setFrozenAck,
    canCloseDialog: modal.canCloseDialog,
    openSettings: modal.openSettings,
    closeSettings: modal.closeSettings,
    openSkills: modal.openSkills,
    closeSkills: modal.closeSkills,
    openMcp: modal.openMcp,
    closeMcp: modal.closeMcp,
    /** Three controls the top bar offers only sometimes, each composed
     * HERE rather than in the markup: whether a control exists is a
     * policy about the app's state — a setting, a live workspace, a
     * plugin's contribution — and the bar's whole say in it is a null
     * check. Each policy is a named door with one home (`doors.ts`, beside
     * the artifacts door), so a hotkey or a command asking the same
     * question asks the same function. */
    openArtifacts: artifactsDoorOpen(settings)
      ? () => void modal.openArtifacts()
      : null,
    dockControl: active && dockDoorOpen(pluginDockTabs.length)
      ? { open: dock !== "hidden", onToggle: () => tools.current?.toggle() }
      : null,
    closeArtifacts: modal.closeArtifacts,
    review: modal.review,
    pushReviewAlert,
    closeReview: modal.closeReview,
    openTasksFromReview: modal.openTasksFromReview,
    /** The Tasks door, gated like the artifacts one: null while the
     * feature is off, so the bar shows no way into a refusal. */
    openTasks: tasksDoors.open,
    /** A team's board, from its card's line; null with no door, as above. */
    openTeamBoard: tasksDoors.openTeamBoard,
    /** A task of a workspace, from its agent's pane; null with no door. */
    openTask: tasksDoors.openFromPane,
    /** A task that holds an artifact, from the Artifacts window; null as above. */
    openTaskFromArtifacts: tasksDoors.openFromArtifacts,
    tasksTarget: modal.tasksTarget,
    closeTasks: modal.closeTasks,
    tasksOpen: modal.tasksOpen,
    tasksFocus: modal.tasksFocus,
    /** Where the Tasks dialog leads back to, and the way there. */
    tasksBack: tasksDoors.back,
    goBackFromTasks: tasksDoors.goBack,
    panesFromTasks: tasksDoors.panes,
    /** The open team, or null at the team cards — the board the Tasks
     * dialog opens on. */
    stageTeamId: openTeamId,
    /** What is folded on the active workspace's board — its view's — and
     * its writes; the Tasks dialog folds through it. */
    boardFolds,
    /** The tasks opened last there, for the dialog's spotlight. */
    recentTasks,
    /** Its recorded sessions, for the trace on a task's card. */
    taskSessions: { records: (active ? deck.journal.records[active.id] : undefined) ?? NO_RECORDS, index: browserShared },
    focusTask: modal.focusTask,
    openStats: modal.openStats,
    closeStats: modal.closeStats,
    selectStatsTab: modal.selectStatsTab,
    settings,
    settingsOpen: modal.settingsOpen,
    settingsSection: modal.settingsSection,
    showBell,
    workspaceForm,
    showWelcome: presence.welcome,
    allArchived: presence.allArchived,
    welcome,
    newWorkspace,
    skillsOpen: modal.skillsOpen,
    mcpOpen: modal.mcpOpen,
    artifactsOpen: modal.artifactsOpen,
    specByPane,
    statsOpen: modal.statsOpen,
    statsTab: modal.statsTab,
    statsSessions,
    statsView,
    unavailableReasons,
    updateState,
    usageLiveAgents,
    selectedPaneId,
    keyboardFocusEnabled: windows.panesInteractive,
  };
}
