import type { ModelChoice } from "@keepdeck/plugin-api";
import {
  findPane,
  findTeam,
  findProject,
  paneFrozenTitle,
  type ArchiveWarnings,
  type DeckState,
  type Pane,
  type PaneSession,
  type Team,
  type TeamSource,
  type TeamLocation,
  type Project,
  type ProjectPlace,
  type TasksBy,
} from "../domain/deck";
import type { ProjectRef } from "../domain/projectInstance";
import type { JournalSlice } from "../domain/journal";
import { nextAutoTitle } from "../presentation/paneAutoTitle";
import type { DeckStore } from "./deckStore";
import { mintProjectId } from "./ids";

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
export type DeckActions = Omit<AllDeckActions, FrameKeyAction | "identifyAssignments" | "applyProjectEdit">;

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

const titleProject = titleLookup<Project>();
const titlePane = titleLookup<Pane>();

// A real title change replaces the list. Keep the ordinary findPane
// for a fresh list and save its result only if the title stayed put.
const firstTitlePane = new WeakMap<Project[], { projectId: string; paneId: string; pane: Pane }>();

function findTitlePane(projects: Project[], projectId: string, paneId: string): Pane | undefined {
  const first = firstTitlePane.get(projects);
  if (!first) return findPane(projects, projectId, paneId);
  if (first.projectId === projectId && first.paneId === paneId) return first.pane;
  const project = titleProject(projects, projectId);
  return project && titlePane(project.panes, paneId);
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
  const sealTitle = (projectId: string, paneId: string): { sealTitle?: string } => {
    const pane = findPane(store.getSnapshot().projects, projectId, paneId);
    const title = pane ? paneFrozenTitle(pane, store.titleAgents()) : undefined;
    return title !== undefined ? { sealTitle: title } : {};
  };
  return {
    /** Is this pane still in the deck? A read, not a transition — background
     * work that outlives the render which started it needs to know whether the
     * pane it is working for is still there, and a no-op dispatch cannot say
     * so. Live against the store, like every action here. */
    hasPane: (projectId: string, paneId: string): boolean =>
      !!findPane(store.getSnapshot().projects, projectId, paneId),
    selectProject: (id: string) => dispatch({ type: "selectProject", id }),
    createProject: (project: Project) =>
      dispatch({ type: "createProject", project, at: nowIso() }),
    /** Mint an id, build the project with it, and insert it — against
     * the latest deck snapshot, in one synchronous state-owner operation, so
     * two creates in one React batch cannot observe or append the same id.
     * The id is drawn against every id that snapshot holds, so the insert
     * cannot be refused; one that is anyway is a broken invariant, thrown. */
    createProjectWithMintedId: (build: (id: string) => Project): Project => {
      const before = store.getSnapshot();
      const project = build(mintProjectId(new Set(before.projects.map((project) => project.id))));
      const next = dispatch({ type: "createProject", project, at: nowIso() });
      if (next === before) throw new Error(`project ${project.id} was not inserted`);
      return project;
    },
    addAgentPane: (id: string, pane: Pane) =>
      dispatch({ type: "addAgentPane", id, pane }),
    applyProjectEdit: (project: Project) => dispatch({ type: "applyProjectEdit", project }),
    /** What a person last started an agent on; null = the CLI's own settings. */
    rememberModel: (ref: ProjectRef, agentType: string, choice: ModelChoice | null) =>
      dispatch({ type: "rememberModel", ref, agentType, choice }),
    moveProject: (id: string, place: ProjectPlace) =>
      dispatch({ type: "moveProject", id, place }),
    closeAgent: (projectId: string, paneId: string) =>
      dispatch({ type: "closeAgent", projectId, paneId, at: nowIso(), ...sealTitle(projectId, paneId) }),
    closeProject: (id: string) =>
      dispatch({ type: "closeProject", id, at: nowIso() }),
    archiveProject: (id: string, panes: readonly string[], park: readonly string[] = []) =>
      dispatch({ type: "archiveProject", id, at: nowIso(), panes, park }),
    settleArchive: (id: string, warnings: ArchiveWarnings) =>
      dispatch({ type: "settleArchive", id, warnings }),
    restoreProject: (id: string) => dispatch({ type: "restoreProject", id }),
    toggleFocus: (projectId: string, paneId: string) =>
      dispatch({ type: "toggleFocus", projectId, paneId }),
    toggleMinimize: (projectId: string, paneId: string) =>
      dispatch({ type: "toggleMinimize", projectId, paneId }),
    restoreSuspendedPane: (projectId: string, paneId: string) =>
      dispatch({ type: "restoreSuspendedPane", projectId, paneId }),
    selectPane: (projectId: string, paneId: string) =>
      dispatch({ type: "selectPane", projectId, paneId }),
    /** Drill into a team on the stage — from its card, a reveal, a door. */
    openTeam: (projectId: string, teamId: string) => dispatch({ type: "openTeam", projectId, teamId }),
    /** Back up to the project's team cards. */
    closeTeam: (projectId: string) => dispatch({ type: "closeTeam", projectId }),
    toggleDock: (projectId: string) => dispatch({ type: "toggleDock", projectId }),
    setDockTab: (projectId: string, tabId: string) =>
      dispatch({ type: "setDockTab", projectId, tabId }),
    teamShown: (teamId: string) => dispatch({ type: "teamShown", teamId }),
    setRecentTasks: (projectId: string, uids: readonly string[]) =>
      dispatch({ type: "setRecentTasks", projectId, uids }),
    setTasksBy: (projectId: string, by: TasksBy) => dispatch({ type: "setTasksBy", projectId, by }),
    setFoldedEpics: (projectId: string, uids: readonly string[]) =>
      dispatch({ type: "setFoldedEpics", projectId, uids }),
    setFoldedGroups: (projectId: string, list: string, groups: readonly string[]) =>
      dispatch({ type: "setFoldedGroups", projectId, list, groups }),
    renamePane: (projectId: string, paneId: string, name: string) =>
      dispatch({ type: "renamePane", projectId, paneId, name }),
    setPaneAutoTitle: (projectId: string, paneId: string, title: string) => {
      const state = store.getSnapshot();
      const pane = findTitlePane(state.projects, projectId, paneId);
      if (!pane) return state;
      const next = nextAutoTitle(pane, title, store.titleAgents());
      if (next === pane.autoTitle) {
        if (!firstTitlePane.has(state.projects)) firstTitlePane.set(state.projects, { projectId, paneId, pane });
        return state;
      }
      return dispatch({ type: "setPaneAutoTitle", projectId, paneId, title: next ?? "" });
    },
    /** Settle a team's roster — name and every member's role — as one
     * change: the one write the roster surfaces make. */
    settleRoster: (
      projectId: string,
      teamId: string,
      name: string,
      members: readonly { paneId: string; role: string; roleId: string | null }[],
    ) => dispatch({ type: "settleRoster", projectId, teamId, name, members }),
    identifyAssignments: (assignments: Readonly<Record<string, string | undefined>>) =>
      dispatch({ type: "identifyAssignments", assignments }),
    hydrate: (state: DeckState) => dispatch({ type: "hydrate", state }),
    clearPaneIdle: (projectId: string, paneId: string) =>
      dispatch({ type: "clearPaneIdle", projectId, paneId }),
    suspendPanes: (projectId: string, paneIds: readonly string[]) =>
      dispatch({ type: "suspendPanes", projectId, paneIds, at: nowIso() }),
    moveSuspendedToTray: (projectId: string, paneId: string) =>
      dispatch({ type: "moveSuspendedToTray", projectId, paneId }),
    requestPanesWake: (projectId: string, paneIds: readonly string[]) =>
      dispatch({ type: "requestPanesWake", projectId, paneIds }),
    failPaneWake: (projectId: string, paneId: string) =>
      dispatch({ type: "failPaneWake", projectId, paneId }),
    parkPane: (projectId: string, paneId: string, reason: "stop" | "restore") =>
      dispatch({ type: "parkPane", projectId, paneId, reason }),
    resetPaneSession: (projectId: string, paneId: string) =>
      dispatch({ type: "resetPaneSession", projectId, paneId }),
    setPaneSession: (
      projectId: string,
      paneId: string,
      session: PaneSession | null,
      transcriptPath?: string,
    ) =>
      dispatch({
        type: "setPaneSession",
        projectId,
        paneId,
        session,
        ...(transcriptPath !== undefined && { transcriptPath }),
        at: nowIso(),
        ...sealTitle(projectId, paneId),
      }),
    /** Is this team still in the deck? A read, like `hasPane`, for the
     * background create that outlives the render which started it. */
    hasTeam: (projectId: string, teamId: string): boolean => {
      const project = findProject(store.getSnapshot().projects, projectId);
      return !!project && findTeam(project, teamId) !== undefined;
    },
    createTeam: (projectId: string, team: Team & { location: TeamLocation }) =>
      dispatch({ type: "createTeam", projectId, team }),
    resolveTeamProvisioning: (
      projectId: string,
      teamId: string,
      worktree: { cwd: string; branch: string; source?: TeamSource | null },
    ) =>
      dispatch({
        type: "resolveTeamProvisioning",
        projectId,
        teamId,
        ...worktree,
      }),
    setTeamProvisioningError: (projectId: string, teamId: string, error: string | null) =>
      dispatch({ type: "setTeamProvisioningError", projectId, teamId, error }),
    renameTeam: (projectId: string, teamId: string, name: string) =>
      dispatch({ type: "renameTeam", projectId, teamId, name }),
    joinTeam: (projectId: string, paneId: string, teamId: string, role: string, roleId: string | null) =>
      dispatch({ type: "joinTeam", projectId, paneId, teamId, role, roleId }),
    dissolveTeam: (projectId: string, teamId: string) =>
      dispatch({ type: "dissolveTeam", projectId, teamId }),
    conversationRan: (paneId: string, sessionId: string, choice: ModelChoice, at: string) =>
      dispatch({ type: "conversationRan", paneId, sessionId, choice, at }),
    hydrateJournal: ({ records, tail }: JournalSlice, complete = true) =>
      dispatch({ type: "hydrateJournal", records, recovered: tail, complete, at: nowIso() }),
    journalFlushed: (count: number) => dispatch({ type: "journalFlushed", count }),
    setProjectPluginSlot: (
      projectId: string,
      projectInstance: Project["instance"],
      pluginId: string,
      value: unknown,
    ) =>
      dispatch({
        type: "setProjectPluginSlot",
        projectId,
        projectInstance,
        pluginId,
        value,
      }),
  };
}
