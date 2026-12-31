import type { ModelChoice } from "@keepdeck/plugin-api";
import {
  findPane,
  findTeam,
  findWorkspace,
  paneFrozenTitle,
  updateWorkspace,
  type ArchiveWarnings,
  type DeckState,
  type Pane,
  type PaneSession,
  type Team,
  type TeamLocation,
  type Workspace,
  type WorkspacePatch,
  type WorkspacePlace,
  type WorkspaceUpdateResult,
  type TasksBy,
} from "../domain/deck";
import type { WorkspaceRef } from "../domain/workspaceInstance";
import type { JournalRecords } from "../domain/journal";
import { nextAutoTitle } from "../presentation/paneAutoTitle";
import type { DeckStore } from "./deckStore";
import { mintWorkspaceId } from "./ids";

/**
 * Every transition the app can ask of the deck, bound to one store — but
 * those that move the key of a team's frame on the stage (FrameKeyAction):
 * the deck is written with those only through its one queue of writes
 * (deckWrites), by its two writers — the owner of the lifecycle's commands
 * and the stage's writer.
 *
 * Plain functions over `dispatch`, deliberately outside React: they carry no
 * view state and nothing about them needs a render, while the code that drives
 * pane lifecycles has to reach them whether or not anything is mounted. The
 * hook adds the subscription; this adds nothing but names.
 *
 * One set per store, so every action is referentially stable — effects may
 * depend on them without a memo of their own. Cached rather than merely
 * documented: the deck has two long-lived callers (the orchestrator and the
 * hook), and the moment an action carries per-instance state — a debounce, a
 * batching buffer — two sets would silently be two behaviours.
 */
export type DeckActions = Omit<AllDeckActions, FrameKeyAction | "identifyAssignments">;

/** Every transition of the deck, the ones that move a frame's key included:
 * the set a draft of the deck's one queue of writes is given (`deckWrites`). */
export type AllDeckActions = ReturnType<typeof buildDeckActions>;

/** The transitions that change the key of a team's frame on the stage — its
 * members, or the view they are shown in. The deck is written with them only
 * once the frame of the deck they make is in: through the deck's one queue
 * of writes, by its two writers. */
export type FrameKeyAction = keyof Pick<
  AllDeckActions,
  | "addAgentPane"
  | "closeAgent"
  | "toggleFocus"
  | "toggleMinimize"
  | "restoreSuspendedPane"
  | "moveSuspendedToTray"
  | "joinTeam"
  | "dissolveTeam"
  | "openTeam"
  | "closeTeam"
  | "requestPanesWake"
>;

/** Journal events carry wall-clock stamps; the reducer stays deterministic by
 * taking them from the action, minted here at the dispatch boundary. */
const nowIso = () => new Date().toISOString();

const byStore = new WeakMap<DeckStore, DeckActions>();

// As more panes report titles, continue each list's search where it
// stopped. Remember the first match for each id, as Array.find does.
function titleLookup<T extends { id: string }>() {
  const lists = new WeakMap<readonly T[], { next: number; found: Map<string, T> }>();
  return (list: readonly T[], id: string): T | undefined => {
    let index = lists.get(list);
    if (!index) {
      index = { next: 0, found: new Map() };
      lists.set(list, index);
    }
    const known = index.found.get(id);
    if (known) return known;
    while (index.next < list.length) {
      const item = list[index.next++];
      const key = item.id;
      if (!index.found.has(key)) index.found.set(key, item);
      if (key === id) return item;
    }
    return undefined;
  };
}

const titleWorkspace = titleLookup<Workspace>();
const titlePane = titleLookup<Pane>();

// A real title change replaces the list. Keep the ordinary findPane
// for a fresh list and save its result only if the title stayed put.
const firstTitlePane = new WeakMap<Workspace[], { wsId: string; paneId: string; pane: Pane }>();

function findTitlePane(workspaces: Workspace[], wsId: string, paneId: string): Pane | undefined {
  const first = firstTitlePane.get(workspaces);
  if (!first) return findPane(workspaces, wsId, paneId);
  if (first.wsId === wsId && first.paneId === paneId) return first.pane;
  const ws = titleWorkspace(workspaces, wsId);
  return ws && titlePane(ws.panes, paneId);
}

export function createDeckActions(store: DeckStore): DeckActions {
  const existing = byStore.get(store);
  if (existing) return existing;
  const actions = buildDeckActions(store);
  byStore.set(store, actions);
  return actions;
}

/** Every transition over `draft`, a deck a write is planned on. Not kept
 * per store, as the bound set is: a draft lives for one step of the queue. */
export function draftActions(draft: DeckStore): AllDeckActions {
  return buildDeckActions(draft);
}

function buildDeckActions(store: DeckStore) {
  const dispatch = store.dispatch;
  /** The title a pane's journal record would freeze with, if the transition
   * seals one — what its header shows right now. */
  const sealTitle = (wsId: string, paneId: string): { sealTitle?: string } => {
    const pane = findPane(store.getSnapshot().workspaces, wsId, paneId);
    const title = pane ? paneFrozenTitle(pane, store.titleAgents()) : undefined;
    return title !== undefined ? { sealTitle: title } : {};
  };
  return {
    /** Is this pane still in the deck? A read, not a transition — background
     * work that outlives the render which started it needs to know whether the
     * pane it is working for is still there, and a no-op dispatch cannot say
     * so. Live against the store, like every action here. */
    hasPane: (wsId: string, paneId: string): boolean =>
      !!findPane(store.getSnapshot().workspaces, wsId, paneId),
    selectWorkspace: (id: string) => dispatch({ type: "selectWorkspace", id }),
    createWorkspace: (workspace: Workspace) =>
      dispatch({ type: "createWorkspace", workspace, at: nowIso() }),
    /** Mint an id, build the workspace with it, and insert it — against
     * the latest deck snapshot, in one synchronous state-owner operation, so
     * two creates in one React batch cannot observe or append the same id.
     * The id is drawn against every id that snapshot holds, so the insert
     * cannot be refused; one that is anyway is a broken invariant, thrown. */
    createWorkspaceWithMintedId: (build: (id: string) => Workspace): Workspace => {
      const before = store.getSnapshot();
      const workspace = build(mintWorkspaceId(new Set(before.workspaces.map((ws) => ws.id))));
      const next = dispatch({ type: "createWorkspace", workspace, at: nowIso() });
      if (next === before) throw new Error(`workspace ${workspace.id} was not inserted`);
      return workspace;
    },
    addAgentPane: (id: string, pane: Pane) =>
      dispatch({ type: "addAgentPane", id, pane }),
    /** Edit one workspace lifetime's own fields. The domain answers first,
     * against the same snapshot the dispatch lands on, so a refusal reaches
     * the caller as a reason instead of vanishing in a no-op dispatch; on
     * success the answer is the array the store holds. */
    updateWorkspace: (ref: WorkspaceRef, patch: WorkspacePatch): WorkspaceUpdateResult => {
      const verdict = updateWorkspace(store.getSnapshot().workspaces, ref, patch);
      if (!verdict.ok) return verdict;
      return { ok: true, workspaces: dispatch({ type: "updateWorkspace", ref, patch }).workspaces };
    },
    /** What a person last started an agent on; null = the CLI's own settings. */
    rememberModel: (ref: WorkspaceRef, agentType: string, choice: ModelChoice | null) =>
      dispatch({ type: "rememberModel", ref, agentType, choice }),
    moveWorkspace: (id: string, place: WorkspacePlace) =>
      dispatch({ type: "moveWorkspace", id, place }),
    closeAgent: (wsId: string, paneId: string) =>
      dispatch({ type: "closeAgent", wsId, paneId, at: nowIso(), ...sealTitle(wsId, paneId) }),
    closeWorkspace: (id: string) =>
      dispatch({ type: "closeWorkspace", id, at: nowIso() }),
    archiveWorkspace: (id: string, panes: readonly string[], park: readonly string[] = []) =>
      dispatch({ type: "archiveWorkspace", id, at: nowIso(), panes, park }),
    settleArchive: (id: string, warnings: ArchiveWarnings) =>
      dispatch({ type: "settleArchive", id, warnings }),
    restoreWorkspace: (id: string) => dispatch({ type: "restoreWorkspace", id }),
    toggleFocus: (wsId: string, paneId: string) =>
      dispatch({ type: "toggleFocus", wsId, paneId }),
    toggleMinimize: (wsId: string, paneId: string) =>
      dispatch({ type: "toggleMinimize", wsId, paneId }),
    restoreSuspendedPane: (wsId: string, paneId: string) =>
      dispatch({ type: "restoreSuspendedPane", wsId, paneId }),
    selectPane: (wsId: string, paneId: string) =>
      dispatch({ type: "selectPane", wsId, paneId }),
    /** Drill into a team on the stage — from its card, a reveal, a door. */
    openTeam: (wsId: string, teamId: string) => dispatch({ type: "openTeam", wsId, teamId }),
    /** Back up to the workspace's team cards. */
    closeTeam: (wsId: string) => dispatch({ type: "closeTeam", wsId }),
    toggleDock: (wsId: string) => dispatch({ type: "toggleDock", wsId }),
    setDockTab: (wsId: string, tabId: string) =>
      dispatch({ type: "setDockTab", wsId, tabId }),
    teamShown: (teamId: string) => dispatch({ type: "teamShown", teamId }),
    setRecentTasks: (wsId: string, uids: readonly string[]) =>
      dispatch({ type: "setRecentTasks", wsId, uids }),
    setTasksBy: (wsId: string, by: TasksBy) => dispatch({ type: "setTasksBy", wsId, by }),
    setFoldedEpics: (wsId: string, uids: readonly string[]) =>
      dispatch({ type: "setFoldedEpics", wsId, uids }),
    setFoldedGroups: (wsId: string, list: string, groups: readonly string[]) =>
      dispatch({ type: "setFoldedGroups", wsId, list, groups }),
    renamePane: (wsId: string, paneId: string, name: string) =>
      dispatch({ type: "renamePane", wsId, paneId, name }),
    setPaneAutoTitle: (wsId: string, paneId: string, title: string) => {
      const state = store.getSnapshot();
      const pane = findTitlePane(state.workspaces, wsId, paneId);
      if (!pane) return state;
      const next = nextAutoTitle(pane, title, store.titleAgents());
      if (next === pane.autoTitle) {
        if (!firstTitlePane.has(state.workspaces)) firstTitlePane.set(state.workspaces, { wsId, paneId, pane });
        return state;
      }
      return dispatch({ type: "setPaneAutoTitle", wsId, paneId, title: next ?? "" });
    },
    /** Settle a team's roster — name and every member's role — as one
     * change: the one write the roster surfaces make. */
    settleRoster: (
      wsId: string,
      teamId: string,
      name: string,
      members: readonly { paneId: string; role: string; roleId: string | null }[],
    ) => dispatch({ type: "settleRoster", wsId, teamId, name, members }),
    identifyAssignments: (assignments: Readonly<Record<string, string | undefined>>) =>
      dispatch({ type: "identifyAssignments", assignments }),
    hydrate: (state: DeckState) => dispatch({ type: "hydrate", state }),
    clearPaneIdle: (wsId: string, paneId: string) =>
      dispatch({ type: "clearPaneIdle", wsId, paneId }),
    suspendPanes: (wsId: string, paneIds: readonly string[]) =>
      dispatch({ type: "suspendPanes", wsId, paneIds, at: nowIso() }),
    moveSuspendedToTray: (wsId: string, paneId: string) =>
      dispatch({ type: "moveSuspendedToTray", wsId, paneId }),
    requestPanesWake: (wsId: string, paneIds: readonly string[]) =>
      dispatch({ type: "requestPanesWake", wsId, paneIds }),
    failPaneWake: (wsId: string, paneId: string) =>
      dispatch({ type: "failPaneWake", wsId, paneId }),
    parkPane: (wsId: string, paneId: string, reason: "stop" | "restore") =>
      dispatch({ type: "parkPane", wsId, paneId, reason }),
    resetPaneSession: (wsId: string, paneId: string) =>
      dispatch({ type: "resetPaneSession", wsId, paneId }),
    setPaneSession: (
      wsId: string,
      paneId: string,
      session: PaneSession | null,
      transcriptPath?: string,
    ) =>
      dispatch({
        type: "setPaneSession",
        wsId,
        paneId,
        session,
        ...(transcriptPath !== undefined && { transcriptPath }),
        at: nowIso(),
        ...sealTitle(wsId, paneId),
      }),
    /** Is this team still in the deck? A read, like `hasPane`, for the
     * background create that outlives the render which started it. */
    hasTeam: (wsId: string, teamId: string): boolean => {
      const ws = findWorkspace(store.getSnapshot().workspaces, wsId);
      return !!ws && findTeam(ws, teamId) !== undefined;
    },
    createTeam: (wsId: string, team: Team & { location: TeamLocation }) =>
      dispatch({ type: "createTeam", wsId, team }),
    resolveTeamProvisioning: (
      wsId: string,
      teamId: string,
      worktree: { cwd: string; branch: string },
    ) =>
      dispatch({
        type: "resolveTeamProvisioning",
        wsId,
        teamId,
        cwd: worktree.cwd,
        branch: worktree.branch,
      }),
    setTeamProvisioningError: (wsId: string, teamId: string, error: string | null) =>
      dispatch({ type: "setTeamProvisioningError", wsId, teamId, error }),
    renameTeam: (wsId: string, teamId: string, name: string) =>
      dispatch({ type: "renameTeam", wsId, teamId, name }),
    joinTeam: (wsId: string, paneId: string, teamId: string, role: string, roleId: string | null) =>
      dispatch({ type: "joinTeam", wsId, paneId, teamId, role, roleId }),
    dissolveTeam: (wsId: string, teamId: string) =>
      dispatch({ type: "dissolveTeam", wsId, teamId }),
    conversationRan: (paneId: string, sessionId: string, choice: ModelChoice, at: string) =>
      dispatch({ type: "conversationRan", paneId, sessionId, choice, at }),
    hydrateJournal: (records: JournalRecords) =>
      dispatch({ type: "hydrateJournal", records, at: nowIso() }),
    journalFlushed: (count: number) => dispatch({ type: "journalFlushed", count }),
    setWorkspacePluginSlot: (
      wsId: string,
      workspaceInstance: Workspace["instance"],
      pluginId: string,
      value: unknown,
    ) =>
      dispatch({
        type: "setWorkspacePluginSlot",
        wsId,
        workspaceInstance,
        pluginId,
        value,
      }),
  };
}
