import { toFront } from "../idList";
import type { Pane, PaneSession } from "./panes";
import {
  emptyJournal,
  flushJournalTail,
  hydrateJournalSlice,
  withJournalEvent,
  type JournalSlice,
} from "../journal";
import {
  addAgentPane,
  archiveProject,
  closeAgent,
  findPane,
  findProject,
  closeProject,
  moveProject,
  rememberModel,
  resolveActiveId,
  restoreProject,
  setProjectPluginSlot,
  settleArchive,
  projectIdsAreUnique,
  type Project,
} from "./projects";
// The pane transforms — one project list in, the next one out.
import {
  clearPaneIdle,
  failPaneWake,
  parkPane,
  renamePane,
  requestPanesWake,
  resetPaneSession,
  setPaneAutoTitle,
  setPaneSession,
  suspendPanes,
} from "./panes";
import { paneBranch, paneExecutionCwd } from "./roots";
import { findTeam, teamIdsOf, teamOfPane, teamsOf } from "./teams/collection";
import {
  createTeam,
  dissolveTeam,
  joinTeam,
  renameTeam,
  resolveTeamProvisioning,
  setTeamProvisioningError,
  settleRoster,
} from "./teams/lifecycle";
import type { DeckAction } from "./reducerActions";
import {
  backToCards,
  foldGroups,
  ALL_TEAMS,
  forgetTeamFolds,
  hidePaneView,
  setViewField,
  unhidePaneView,
  type ProjectView,
} from "./projectView";
import { liveSpotlights, toggledSpotlight } from "./spotlights";

export type { DeckAction } from "./reducerActions";
export { ALL_TEAMS, type TasksBy } from "./projectView";
export type { ProjectView, ProjectViewMap } from "./projectView";

/**
 * The deck's interdependent state: the projects, which one is active, and the
 * per-project view state. Kept in one reducer so the close transitions clean
 * focus atomically — the App's old hand-rolled "three setStates per close" was
 * the thing that, if one was missed, left the border or maximize pointing at a
 * removed pane ([S1]). The selection is settled in the same change by the
 * deck's store, among the panes the stage shows (`stage/selection.ts`).
 */
export interface DeckState {
  projects: Project[];
  activeId: string;
  /** The project session journal ([F8]): folded records + the outbox of
   * events awaiting their `journal.jsonl` append. Maintained by the SAME
   * transitions that touch panes, so seal-on-close is atomic. Persisted in
   * its own document, never in deck.json. */
  journal: JournalSlice;
  /** Per-project view state (maximize, selection, dock open, dock tab), one
   * entry per project (absent = all defaults). Replaces the old parallel
   * focusByProject/selectByProject/dockByProject maps: closing a project drops ONE entry,
   * and a new per-project concern is a field on `ProjectView`, not a new
   * top-level map. */
  viewByProject: Record<string, ProjectView>;
  /** The teams that were on screen, by id, the latest first: of every
   * project, so no one's view holds them. A team that is gone leaves with
   * the next one shown; one of an archived project stays. */
  recentTeams: readonly string[];
}

export const initialDeckState: DeckState = {
  projects: [],
  activeId: "",
  viewByProject: {},
  recentTeams: [],
  journal: emptyJournal,
};

/** Reporter bindings, resumed panes and gaps recovered at boot all write
 * the same event from the pane's own execution directory and branch. */
export function bindSession(
  journal: JournalSlice,
  project: Project,
  pane: Pane,
  session: PaneSession,
  transcriptPath?: string,
): JournalSlice {
  const cwd = paneExecutionCwd(project, pane);
  if (cwd === null) return journal;
  const branch = paneBranch(project, pane);
  const team = teamOfPane(project, pane);
  return withJournalEvent(journal, {
    e: "bound",
    v: 1,
    projectId: project.id,
    record: {
      agent: pane.agentType,
      sessionId: session.id,
      cwd,
      ...(branch !== undefined && { branch }),
      teamId: team.id,
      team: team.name,
      ...(pane.yolo && { yolo: true }),
      ...(transcriptPath !== undefined && { transcriptPath }),
      boundAt: session.boundAt,
      paneId: pane.id,
    },
  });
}

/** Rebuild deck state around a projects transform, but only when it actually
 * changed the array: a transform that returns the same ref (a no-op — a
 * same-value rebind, a repeated OSC title, a closed pane's late result) yields
 * the same state ref, so a re-fired effect causes no re-render. */
function withProjects(state: DeckState, projects: Project[]): DeckState {
  return projects === state.projects ? state : { ...state, projects };
}

/** The view-map counterpart of [`withProjects`]: a `setViewField` that
 * changed nothing (re-picking the current tab, re-selecting the current pane)
 * returns the same map ref → the same state ref → no re-render. */
function withView(
  state: DeckState,
  viewByProject: Record<string, ProjectView>,
): DeckState {
  return viewByProject === state.viewByProject ? state : { ...state, viewByProject };
}

export function deckReducer(state: DeckState, action: DeckAction): DeckState {
  switch (action.type) {
    case "selectProject": {
      const project = state.projects.find((w) => w.id === action.id);
      // Nobody is IN an archived project — not a click, not a command, not
      // a deep link: restore it first. The one rule every door relies on.
      if (project?.archived) return state;
      return { ...state, activeId: action.id };
    }
    case "createProject": {
      const { project } = action;
      // An id is one live-deck slot. Allocation normally prevents a duplicate,
      // but the state owner enforces the invariant too so imported/programmatic
      // actions cannot make selectors ambiguous or one close remove two rows.
      if (state.projects.some((existing) => existing.id === project.id)) return state;
      return {
        ...state,
        projects: [...state.projects, project],
        activeId: project.id,
      };
    }
    case "addAgentPane": {
      const projects = addAgentPane(state.projects, action.id, action.pane);
      // The deck only adds the pane: what the person sees of it — the
      // selection, the maximize, the project on screen — is its landing's
      // (presentation/stage/landing), by who asked for it, written in the
      // same step by the deck's owner of the lifecycle's commands.
      const appended = projects
        .find((w) => w.id === action.id)
        ?.panes.some((p) => p.id === action.pane.id);
      if (!appended) return { ...state, projects };
      const project = findProject(projects, action.id);
      // A pane arriving WITH a session (journal resume) claims its record:
      // the reporter's later same-id re-report is a binding no-op, so this
      // is the transition that flips the row back to live.
      let journal = state.journal;
      if (project && action.pane.session) {
        journal = bindSession(journal, project, action.pane, action.pane.session);
      }
      return { ...state, projects, journal };
    }
    case "applyProjectEdit":
      return withProjects(state, state.projects.map((project) => project.instance === action.project.instance ? action.project : project));
    case "rememberModel":
      return withProjects(state, rememberModel(state.projects, action.ref, action.agentType, action.choice));
    case "moveProject":
      // moveProject returns the same ref on a no-op move → skip the re-render.
      return withProjects(
        state,
        moveProject(state.projects, action.id, action.place),
      );
    case "closeAgent": {
      const { projectId, paneId } = action;
      const panes = state.projects.find((w) => w.id === projectId)?.panes;
      const closing = panes?.find((p) => p.id === paneId);
      const projects = closeAgent(state.projects, projectId, paneId);
      // Seal the pane's journal record in the SAME transition that removes
      // the pane — the row's title freezes to what the header showed.
      const journal = closing?.session
        ? withJournalEvent(state.journal, {
            e: "sealed",
            v: 1,
            projectId,
            agent: closing.agentType,
            sessionId: closing.session.id,
            title: action.sealTitle,
            at: action.at,
          })
        : state.journal;
      const view = state.viewByProject[projectId];
      let viewByProject = state.viewByProject;
      // Drop every maximize that no longer RESOLVES over the survivors — not
      // only the closed pane's. A key left on a now-solo team is masked
      // (solo never maximizes) but springs back on the NEXT added pane,
      // rendering it hidden and invisible.
      const survivorsProject = findProject(projects, projectId);
      if (view?.focus !== undefined && survivorsProject) {
        viewByProject = setViewField(viewByProject, projectId, "focus", liveSpotlights(survivorsProject, view.focus));
      }
      // The highlight is not moved here: where it goes among the panes the
      // stage shows now is presentation's (`stage/selection.ts`), settled in
      // the same change by the deck's store.
      // Drop the closed pane from both hidden lists so it can't linger as a
      // stale chip/bar (the layout ignores stale ids at render, but the
      // stored lists are kept tidy here, mirroring the focus cleanup).
      viewByProject = unhidePaneView(viewByProject, projectId, "minimized", [paneId]);
      viewByProject = unhidePaneView(viewByProject, projectId, "suspendedTray", [paneId]);
      return { ...state, projects, viewByProject, journal };
    }
    case "closeProject": {
      if (!findProject(state.projects, action.id)) return state;
      const projects = closeProject(state.projects, action.id);
      const activeId = resolveActiveId(projects, state.activeId);
      // The whole view entry — focus, selection, dock, dock tab — goes with
      // the project in one drop.
      const { [action.id]: _closed, ...viewByProject } = state.viewByProject;
      // The project's journal goes with it, in the same drop.
      const journal = withJournalEvent(state.journal, {
        e: "projectClosing",
        v: 1,
        projectId: action.id,
        at: action.at,
      });
      return { ...state, projects, activeId, viewByProject, journal };
    }
    case "archiveProject": {
      const projects = archiveProject(state.projects, action.id, action.at, action.panes, action.park);
      if (projects === state.projects) return state;
      // It leaves the strip at once, and the person lands on the first
      // visible project (or none). Its own view is kept whole for restore.
      const activeId = resolveActiveId(projects, state.activeId);
      return { ...state, projects, activeId };
    }
    case "settleArchive":
      return withProjects(state, settleArchive(state.projects, action.id, action.warnings));
    case "restoreProject": {
      const projects = restoreProject(state.projects, action.id);
      if (projects === state.projects) return state;
      // Back where it was in the strip, and in front of the person.
      return { ...state, projects, activeId: action.id };
    }
    case "toggleFocus": {
      const { projectId, paneId } = action;
      const project = findProject(state.projects, projectId);
      if (!project) return state;
      return withView(
        state,
        setViewField(state.viewByProject, projectId, "focus", toggledSpotlight(project, state.viewByProject[projectId]?.focus, paneId)),
      );
    }
    case "toggleMinimize": {
      const { projectId, paneId } = action;
      const view = state.viewByProject[projectId];
      const current = view?.minimized ?? [];
      const isMinimized = current.includes(paneId);
      if (!isMinimized) {
        return withView(
          state,
          hidePaneView(state.viewByProject, projectId, paneId, "minimized"),
        );
      }
      // Restoring only takes it off the list: what else a pane brought back
      // changes — the selection, its grid's maximize — is the "back" of
      // presentation (`stage/unhide.ts`).
      return withView(state, unhidePaneView(state.viewByProject, projectId, "minimized", [paneId]));
    }
    case "restoreSuspendedPane":
      // Only the tray placement comes off — a manual minimize is its own
      // and stays; the rest of a "back" is presentation's (`stage/unhide.ts`).
      return withView(state, unhidePaneView(state.viewByProject, action.projectId, "suspendedTray", [action.paneId]));
    case "selectPane":
      return withView(
        state,
        setViewField(state.viewByProject, action.projectId, "select", action.paneId),
      );
    case "openTeam": {
      const { projectId, teamId } = action;
      const project = state.projects.find((w) => w.id === projectId);
      if (!project || !findTeam(project, teamId)) return state;
      // Where the highlight lands on the team is presentation's
      // (`stage/selection.ts`), settled in the same change by the deck's
      // store. Every team keeps its own spotlight (`ProjectView.focus`):
      // the one this team was left with comes back, and the one just left
      // waits.
      return withView(state, setViewField(state.viewByProject, projectId, "teamOpen", teamId));
    }
    case "closeTeam":
      return withView(state, backToCards(state.viewByProject, action.projectId));
    case "toggleDock": {
      const open = state.viewByProject[action.projectId]?.dock ?? false;
      return withView(
        state,
        setViewField(state.viewByProject, action.projectId, "dock", open ? undefined : true),
      );
    }
    case "setDockTab":
      return withView(
        state,
        setViewField(state.viewByProject, action.projectId, "dockTab", action.tabId),
      );
    case "setFoldedEpics":
      // A project's view only while it is open on the deck; none folded
      // is no entry at all.
      if (!state.projects.some((project) => project.id === action.projectId)) return state;
      return withView(
        state,
        setViewField(state.viewByProject, action.projectId, "foldedEpics", action.uids.length > 0 ? action.uids : undefined),
      );
    case "setTasksBy":
      if (!state.projects.some((project) => project.id === action.projectId)) return state;
      return withView(state, setViewField(state.viewByProject, action.projectId, "tasksBy", action.by === "status" ? undefined : action.by));
    case "teamShown": {
      const teams = teamIdsOf(state.projects);
      if (!teams.has(action.teamId)) return state;
      const recentTeams = toFront(state.recentTeams, action.teamId, (id) => teams.has(id));
      return recentTeams === state.recentTeams ? state : { ...state, recentTeams };
    }
    case "setRecentTasks":
      if (!state.projects.some((project) => project.id === action.projectId)) return state;
      return withView(state, setViewField(state.viewByProject, action.projectId, "recentTasks", action.uids.length > 0 ? action.uids : undefined));
    case "setFoldedGroups": {
      // A team's entry only while the project has the team; the list of
      // all has its own whatever the teams.
      const project = state.projects.find((one) => one.id === action.projectId);
      if (project === undefined || (action.list !== ALL_TEAMS && !teamsOf(project).some((team) => team.id === action.list))) return state;
      return withView(state, foldGroups(state.viewByProject, action.projectId, action.list, action.groups));
    }
    case "renamePane":
      return {
        ...state,
        projects: renamePane(
          state.projects,
          action.projectId,
          action.paneId,
          action.name,
        ),
      };
    case "setPaneAutoTitle":
      // The helper is a no-op (same array ref) for an unchanged/absent pane.
      return withProjects(
        state,
        setPaneAutoTitle(state.projects, action.projectId, action.paneId, action.title),
      );
    case "identifyAssignments": {
      let changed = false;
      const projects = state.projects.map((project) => {
        let touched = false;
        const panes = project.panes.map((pane) => {
          const assignmentUuid = action.assignments[pane.id];
          if (assignmentUuid === undefined || pane.team.assignmentUuid !== undefined) return pane;
          touched = true;
          return { ...pane, team: { ...pane.team, assignmentUuid } };
        });
        if (!touched) return project;
        changed = true;
        return { ...project, panes };
      });
      return changed ? withProjects(state, projects) : state;
    }
    case "settleRoster":
      // Same no-op contract. Whether the roster is a valid shape is decided
      // before the dispatch, by the role catalog — this rung only applies
      // it, whole.
      return withProjects(
        state,
        settleRoster(state.projects, action.projectId, action.teamId, action.name, action.members),
      );
    case "hydrate":
      // deck.json knows nothing of the journal — keep the live slice (its
      // own hydration is the separate `hydrateJournal`, sequenced after).
      return projectIdsAreUnique(action.state.projects)
        ? { ...action.state, journal: state.journal }
        : state;
    case "clearPaneIdle":
      // clearPaneIdle returns the same ref for an absent/already-live pane, so
      // a re-fired revive effect causes no re-render.
      return withProjects(
        state,
        clearPaneIdle(state.projects, action.projectId, action.paneId),
      );
    case "suspendPanes":
      // One change for the whole cohort — one snapshot, one save. The same
      // ref back for panes that are absent, already suspended or still
      // provisioning, so a repeated gesture re-renders nothing.
      return withProjects(
        state,
        suspendPanes(state.projects, action.projectId, action.paneIds, action.at),
      );
        case "moveSuspendedToTray": {
      // Only a pane the suspend actually stopped goes to the tray: a refused
      // or never-made suspend leaves no marker, and so no tray entry.
      const pane = findPane(state.projects, action.projectId, action.paneId);
      if (pane?.idle?.reason !== "suspended") return state;
      return withView(
        state,
        hidePaneView(state.viewByProject, action.projectId, action.paneId, "suspendedTray"),
      );
    }
    case "requestPanesWake": {
      // The marker and the tray in ONE change: a pane that is rising and a
      // pane still shelved as suspended are never both true at once. Only
      // the panes the ask actually woke leave the tray — one in an archived
      // project stays down, and stays shelved.
      const projects = requestPanesWake(state.projects, action.projectId, action.paneIds);
      if (projects === state.projects) return state;
      const woken = action.paneIds.filter(
        (paneId) => findPane(projects, action.projectId, paneId)?.idle?.reason === "waking",
      );
      return {
        ...state,
        projects,
        viewByProject: unhidePaneView(state.viewByProject, action.projectId, "suspendedTray", woken),
      };
    }
    case "failPaneWake":
      return withProjects(
        state,
        failPaneWake(state.projects, action.projectId, action.paneId),
      );
    case "parkPane":
      return withProjects(
        state,
        parkPane(state.projects, action.projectId, action.paneId, action.reason),
      );
    case "resetPaneSession":
      return withProjects(
        state,
        resetPaneSession(state.projects, action.projectId, action.paneId),
      );
    case "setPaneSession": {
      const { projectId, paneId, session } = action;
      const project = findProject(state.projects, projectId);
      const pane = project && findPane(state.projects, projectId, paneId);
      if (pane?.start?.kind === "unresolved") return state;
      // A same-id rebind leaves the PANE untouched — there is nothing to
      // change about it — but it is not a no-op for the JOURNAL. Boot demotes
      // every loaded `live` record to `closed`, and a restored pane resuming
      // its recorded session re-reports the SAME id; that re-report is the
      // only signal that the record is live again. Returning here on the
      // unchanged array skipped the `bound` below, so a running agent's row
      // stayed "Closed", dated at the boot instant, for the pane's whole life
      // — and `hydrateJournalSlice` documents the flip that never happened.
      const projects = setPaneSession(state.projects, projectId, paneId, session);
      if (!project || !pane) return withProjects(state, projects);
      let journal = state.journal;
      const prev = pane.session;
      if (prev && prev.id !== session?.id) {
        // The pane moved on (/clear, /new, start-new) — its old session is
        // history now, titled as the header showed at the switch.
        journal = withJournalEvent(journal, {
          e: "sealed",
          v: 1,
          projectId,
          agent: pane.agentType,
          sessionId: prev.id,
          title: action.sealTitle,
          at: action.at,
        });
      }
      if (session) {
        journal = bindSession(journal, project, pane, session, action.transcriptPath);
      }
      // Identity is still preserved for a genuine no-op — clearing a pane that
      // is already clear touches neither side.
      if (projects === state.projects && journal === state.journal) {
        return state;
      }
      return { ...state, projects, journal };
    }
    case "conversationRan": {
      const { paneId, sessionId, choice, at } = action;
      const project = state.projects.find((w) => w.panes.some((p) => p.id === paneId));
      // Only of the conversation the pane is in: a late word of the one it
      // left is dropped, since a current one comes again on its own.
      const pane = project && findPane(state.projects, project.id, paneId);
      if (!project || pane?.session?.id !== sessionId) return state;
      const journal = withJournalEvent(state.journal, { e: "ran", v: 1, projectId: project.id, agent: pane.agentType, sessionId, choice, at });
      return journal === state.journal ? state : { ...state, journal };
    }
    case "createTeam":
      return withProjects(state, createTeam(state.projects, action.projectId, action.team));
    case "resolveTeamProvisioning":
      // Same ref when the team was dissolved mid-create — the late result of
      // a background create must not resurrect anything.
      return withProjects(
        state,
        resolveTeamProvisioning(state.projects, action.projectId, action.teamId, {
          cwd: action.cwd,
          branch: action.branch,
          source: action.source,
        }),
      );
    case "setTeamProvisioningError":
      return withProjects(
        state,
        setTeamProvisioningError(state.projects, action.projectId, action.teamId, action.error),
      );
    case "renameTeam":
      return withProjects(
        state,
        renameTeam(state.projects, action.projectId, action.teamId, action.name),
      );
    case "joinTeam":
      return withProjects(
        state,
        joinTeam(state.projects, action.projectId, action.paneId, action.teamId, action.role, action.roleId),
      );
    case "dissolveTeam": {
      const projects = dissolveTeam(state.projects, action.projectId, action.teamId);
      if (projects === state.projects) return state;
      // The open team going is the person's way back to the cards.
      const viewByProject =
        state.viewByProject[action.projectId]?.teamOpen === action.teamId
          ? backToCards(state.viewByProject, action.projectId)
          : state.viewByProject;
      return { ...state, projects, viewByProject: forgetTeamFolds(viewByProject, action.projectId, action.teamId) };
    }
    case "setProjectPluginSlot":
      if (
        state.projects.find((project) => project.id === action.projectId)
          ?.instance !== action.projectInstance
      ) {
        return state;
      }
      return withProjects(
        state,
        setProjectPluginSlot(
          state.projects,
          action.projectId,
          action.pluginId,
          action.value,
        ),
      );
    case "hydrateJournal": {
      // A loaded key survives for a live project; one whose project is
      // gone is pruned — history goes with its project. No id a project
      // is created with this run can name a loaded key: ids are minted, never
      // reused.
      const keepProjectIds = new Set(state.projects.map((w) => w.id));
      return {
        ...state,
        journal: hydrateJournalSlice(
          state.journal,
          action.records,
          keepProjectIds,
          action.at,
          action.complete,
          action.recovered,
        ),
      };
    }
    case "journalFlushed": {
      const journal = flushJournalTail(state.journal, action.count);
      return journal === state.journal ? state : { ...state, journal };
    }
  }
}
