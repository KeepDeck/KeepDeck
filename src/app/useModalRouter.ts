import type { ReviewDestination } from "./reviewNotices";
import { useState } from "react";
import { isStatsTab, type StatsTab } from "../domain/usage/statsTabs";
import { cameFromAfter, focusAfter, type BoardTarget, type TaskFocus } from "../presentation/tasks/dialogState";

/** A door that brings a workspace on screen with its dialog: the workspace on
 * screen `from` which it does, and the one it brings. */
export interface Arrival {
  from: string | null;
  to: string;
}

/**
 * THE owner of the app-surface dialog layer: which of the exclusive
 * dialogs (settings, statistics, skills, MCP servers, artifacts, review, tasks,
 * workspaces, the palette that leads to a team) is open, and every verb that
 * opens, closes or retargets one. All entry points — toolbar, hotkey,
 * update banner, notification deep link, future command — speak these
 * verbs, so the gate ("one dialog at a time, never over a transaction")
 * and each open/close sequence live here once. A new dialog adds its flag
 * and verbs HERE instead of hand-assembling them at its call sites.
 *
 * Transactions (agent confirms, close flow, fork, the alert queue, the
 * frozen notice) are owned by their flows; the router only consumes the
 * fact that one is up. Close verbs no-op while it is: useEscape handlers
 * stack, so when an alert paints over a dialog, one Escape press would
 * otherwise dismiss the alert AND close the dialog underneath it. While a
 * transaction is up, Escape belongs to IT.
 */
export function useModalRouter({
  transactionOpen,
}: {
  transactionOpen: boolean;
}) {
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [settingsSection, setSettingsSection] = useState<string | undefined>();
  const [skillsOpen, setSkillsOpen] = useState(false);
  const [mcpOpen, setMcpOpen] = useState(false);
  const [artifactsOpen, setArtifactsOpen] = useState(false);
  const [review, setReview] = useState<ReviewDestination | null>(null);
  const [tasksOpen, setTasksOpen] = useState(false);
  /** The task the dialog should land on, when a door named one — with its
   * workspace, as the one on screen can change under the dialog. */
  const [tasksFocus, setTasksFocus] = useState<TaskFocus | null>(null);
  /** The team whose board a door opened, when it named one. */
  const [tasksTarget, setTasksTarget] = useState<BoardTarget | null>(null);
  /** The workspace on screen before a notification brought another one with
   * the dialog: where its Back leads. */
  const [tasksCameFrom, setTasksCameFrom] = useState<string | null>(null);
  const [workspacesScreen, setWorkspacesScreen] = useState<"closed" | "list" | "create">("closed");
  /** The workspace the window shows, when a door named one. */
  const [workspacesFocus, setWorkspacesFocus] = useState<string | null>(null);
  const [goToOpen, setGoToOpen] = useState(false);
  const [statsOpen, setStatsOpen] = useState(false);
  const [statsTab, setStatsTab] = useState<StatsTab>("overview");

  const workspacesOpen = workspacesScreen !== "closed";
  const workspaceCreationOpen = workspacesScreen === "create";
  const anyDialogOpen =
    settingsOpen || statsOpen || skillsOpen || mcpOpen || artifactsOpen || review !== null || tasksOpen || workspacesOpen || goToOpen;
  const canOpenDialog = !transactionOpen && !anyDialogOpen;

  const openSettings = (sectionId?: string): boolean => {
    if (!canOpenDialog) return false;
    setSettingsSection(sectionId);
    setSettingsOpen(true);
    return true;
  };
  const closeSettings = () => {
    if (transactionOpen) return;
    setSettingsOpen(false);
    setSettingsSection(undefined);
  };

  const openSkills = (): boolean => {
    if (!canOpenDialog) return false;
    setSkillsOpen(true);
    return true;
  };
  const closeSkills = () => {
    if (transactionOpen) return;
    setSkillsOpen(false);
  };

  const openMcp = (): boolean => {
    if (!canOpenDialog) return false;
    setMcpOpen(true);
    return true;
  };
  const closeMcp = () => {
    if (transactionOpen) return;
    setMcpOpen(false);
  };

  const showReview = (destination: ReviewDestination) => {
    if (canOpenDialog && destination.current()) setReview(destination);
  };
  const closeReview = () => {
    if (!transactionOpen) setReview(null);
  };

  const openArtifacts = (): boolean => {
    if (!canOpenDialog) return false;
    setArtifactsOpen(true);
    return true;
  };
  const closeArtifacts = () => {
    if (transactionOpen) return;
    setArtifactsOpen(false);
  };

  /** Tasks, the Stats shape: a deep link naming a task while the dialog is
   * already open refocuses it instead of being swallowed; closing forgets
   * the focus. */
  const canOpenTasks = tasksOpen || canOpenDialog;
  const openTasks = (focus?: TaskFocus | null, arrival?: Arrival): boolean => {
    if (!canOpenTasks) return false;
    if (arrival) setTasksCameFrom((kept) => cameFromAfter(kept, arrival.from, arrival.to));
    if (tasksOpen) {
      if (focus) setTasksFocus(focus);
      return true;
    }
    setTasksFocus(focus ?? null);
    setTasksOpen(true);
    return true;
  };
  /** Tasks on a team's board. A door of its own, not a form of `openTasks`:
   * the card that asks lies under every dialog, so it never finds one open. */
  const openTeamBoard = (target: BoardTarget): boolean => {
    if (!canOpenDialog) return false;
    setTasksTarget(target);
    setTasksOpen(true);
    return true;
  };
  /** Tasks on `focus`, in the place of the Artifacts window: one step, as a
   * door asked while another window is up opens nothing. */
  const openTasksFromArtifacts = (focus: TaskFocus): void => {
    if (!artifactsOpen || transactionOpen) return;
    setArtifactsOpen(false);
    setTasksFocus(focus);
    setTasksOpen(true);
  };
  const openTasksFromReview = (focus: TaskFocus) => {
    if (!review?.current() || transactionOpen || review.workspace.id !== focus.workspaceId) return;
    setReview(null);
    setTasksFocus(focus);
    setTasksOpen(true);
  };
  const closeTasks = () => {
    if (transactionOpen) return;
    setTasksOpen(false);
    setTasksTarget(null);
    setTasksFocus(null);
    setTasksCameFrom(null);
  };
  /** The dialog's own selection moves through the same seam the deep link
   * uses, so one owner holds which task is open. It names the workspace of
   * the board that asked: an answer can land after another took its place. */
  const focusTask = (workspaceId: string, taskId: string | null) =>
    setTasksFocus((now) => focusAfter(now, workspaceId, taskId));

  /** The Workspaces window, the Tasks shape: a door naming a workspace while
   * the window is open refocuses it; closing forgets the focus. */
  const openWorkspaces = (wsId?: string | null): boolean => {
    if (workspaceCreationOpen) return false;
    if (workspacesOpen) {
      if (wsId) setWorkspacesFocus(wsId);
      return true;
    }
    if (!canOpenDialog) return false;
    setWorkspacesFocus(wsId ?? null);
    setWorkspacesScreen("list");
    return true;
  };
  const dismissWorkspaces = () => {
    setWorkspacesScreen("closed");
    setWorkspacesFocus(null);
  };
  const closeWorkspaces = () => {
    if (!transactionOpen && workspacesScreen === "list") dismissWorkspaces();
  };
  const focusWorkspace = (wsId: string | null) => setWorkspacesFocus(wsId);
  const openWorkspaceCreation = () => {
    if (!transactionOpen && workspacesScreen === "list") setWorkspacesScreen("create");
  };
  const cancelWorkspaceCreation = () => {
    if (!transactionOpen && workspaceCreationOpen) setWorkspacesScreen("list");
  };

  const openGoTo = (): boolean => {
    if (!canOpenDialog) return false;
    setGoToOpen(true);
    return true;
  };
  /** Replace the palette in one transition. The normal Tasks door is
   * intentionally closed while any other dialog owns the screen. */
  const openTasksFromGoTo = (focus: TaskFocus, from: string): boolean => {
    if (!goToOpen || transactionOpen) return false;
    setGoToOpen(false);
    setTasksCameFrom(cameFromAfter(null, from, focus.workspaceId));
    setTasksFocus(focus);
    setTasksOpen(true);
    return true;
  };
  const closeGoTo = () => {
    if (transactionOpen) return;
    setGoToOpen(false);
  };

  /** The Stats trio: a deep link arriving while the dialog is already open
   * switches tabs instead of being swallowed; closing resets to Overview. */
  const openStats = (tab?: StatsTab | null): boolean => {
    const next = isStatsTab(tab) ? tab : undefined;
    if (statsOpen) {
      if (next !== undefined) setStatsTab(next);
      return true;
    }
    if (!canOpenDialog) return false;
    setStatsTab(next ?? "overview");
    setStatsOpen(true);
    return true;
  };
  const closeStats = () => {
    if (transactionOpen) return;
    setStatsOpen(false);
    setStatsTab("overview");
  };
  const selectStatsTab = (tab: StatsTab) => setStatsTab(tab);

  return {
    anyDialogOpen,
    canOpenDialog,
    /** Whether a dialog may close itself right now. Every close verb below
     * already refuses while a transaction is up; a dialog that owns an Escape
     * listener has to know BEFORE it cancels the press, or it swallows one it
     * will not act on. */
    canCloseDialog: !transactionOpen,
    settingsOpen,
    settingsSection,
    openSettings,
    closeSettings,
    skillsOpen,
    openSkills,
    closeSkills,
    mcpOpen,
    openMcp,
    closeMcp,
    artifactsOpen,
    openArtifacts,
    closeArtifacts,
    review,
    showReview,
    closeReview,
    tasksOpen,
    tasksFocus,
    tasksTarget,
    tasksCameFrom,
    /** Whether `openTasks` would open or refocus the dialog now. */
    canOpenTasks,
    openTasks,
    openTeamBoard,
    openTasksFromArtifacts,
    openTasksFromReview,
    openTasksFromGoTo,
    closeTasks,
    focusTask,
    workspacesOpen,
    workspacesFocus,
    openWorkspaces,
    closeWorkspaces,
    focusWorkspace,
    workspaceCreationOpen,
    openWorkspaceCreation,
    cancelWorkspaceCreation,
    /** What was asked over the window is made: it goes, though the form that
     * made it is still up in this render. */
    finishInWorkspaces: dismissWorkspaces,
    goToOpen,
    openGoTo,
    closeGoTo,
    statsOpen,
    statsTab,
    openStats,
    closeStats,
    selectStatsTab,
  };
}
