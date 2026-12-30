import { toFront } from "../idList";
import type { Pane, PaneSession } from "./panes";
import {
  emptyJournal,
  flushJournalTail,
  hydrateJournalSlice,
  withJournalEvent,
  type JournalEvent,
  type JournalSlice,
} from "../journal";
import {
  addAgentPane,
  archiveWorkspace,
  closeAgent,
  findPane,
  findWorkspace,
  closeWorkspace,
  moveWorkspace,
  rememberModel,
  updateWorkspace,
  resolveActiveId,
  restoreWorkspace,
  setWorkspacePluginSlot,
  settleArchive,
  workspaceIdsAreUnique,
  type Workspace,
} from "./workspaces";
// The pane transforms — one workspace list in, the next one out.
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
import { findTeam, teamIdsOf, teamNameOf, teamsOf } from "./teams/collection";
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
  type WorkspaceView,
} from "./workspaceView";
import { liveSpotlights, toggledSpotlight } from "./spotlights";

export type { DeckAction } from "./reducerActions";
export { ALL_TEAMS, type TasksBy } from "./workspaceView";
export type { WorkspaceView, WorkspaceViewMap } from "./workspaceView";

/**
 * The deck's interdependent state: the workspaces, which one is active, and the
 * per-workspace view state. Kept in one reducer so the close transitions clean
 * focus atomically — the App's old hand-rolled "three setStates per close" was
 * the thing that, if one was missed, left the border or maximize pointing at a
 * removed pane ([S1]). The selection is settled in the same change by the
 * deck's store, among the panes the stage shows (`stage/selection.ts`).
 */
export interface DeckState {
  workspaces: Workspace[];
  activeId: string;
  /** The workspace session journal ([F8]): folded records + the outbox of
   * events awaiting their `journal.jsonl` append. Maintained by the SAME
   * transitions that touch panes, so seal-on-close is atomic. Persisted in
   * its own document, never in deck.json. */
  journal: JournalSlice;
  /** Per-workspace view state (maximize, selection, dock open, dock tab), one
   * entry per workspace (absent = all defaults). Replaces the old parallel
   * focusByWs/selectByWs/dockByWs maps: closing a workspace drops ONE entry,
   * and a new per-workspace concern is a field on `WorkspaceView`, not a new
   * top-level map. */
  viewByWs: Record<string, WorkspaceView>;
  /** The teams that were on screen, by id, the latest first: of every
   * workspace, so no one's view holds them. A team that is gone leaves with
   * the next one shown; one of an archived workspace stays. */
  recentTeams: readonly string[];
}

export const initialDeckState: DeckState = {
  workspaces: [],
  activeId: "",
  viewByWs: {},
  recentTeams: [],
  journal: emptyJournal,
};

/** The `bound` journal event for a pane's session — how a pane becomes a
 * journal record, in ONE place: both binding paths (a reporter postback via
 * `setPaneSession`, a resume-minted pane via `addAgentPane`) must record the
 * same shape, or a field added to the model silently goes missing on one. */
function boundEventFor(
  ws: Workspace,
  pane: Pane,
  session: PaneSession,
  transcriptPath?: string,
): JournalEvent {
  const branch = paneBranch(ws, pane);
  // The team's NAME, for the row alone: a resume goes by the directory.
  const team = teamNameOf(ws, pane);
  return {
    e: "bound",
    v: 1,
    wsId: ws.id,
    record: {
      agent: pane.agentType,
      sessionId: session.id,
      // The journal attributes a session to a directory, and a session is
      // bound only once the pane has a process — so the formula never answers
      // null on this path. The workspace cwd stands in rather than widening
      // the journal schema to a nullable cwd for a branch that cannot run:
      // the record's readers want a string (the session search lower-cases
      // every field it has, the session list copies the cwd into its rows).
      // The directory-formula guard test names this line as its one allowance.
      cwd: paneExecutionCwd(ws, pane) ?? ws.cwd,
      ...(branch !== undefined && { branch }),
      team,
      ...(pane.yolo && { yolo: true }),
      ...(transcriptPath !== undefined && { transcriptPath }),
      boundAt: session.boundAt,
      paneId: pane.id,
    },
  };
}

/** Rebuild deck state around a workspaces transform, but only when it actually
 * changed the array: a transform that returns the same ref (a no-op — a
 * same-value rebind, a repeated OSC title, a closed pane's late result) yields
 * the same state ref, so a re-fired effect causes no re-render. */
function withWorkspaces(state: DeckState, workspaces: Workspace[]): DeckState {
  return workspaces === state.workspaces ? state : { ...state, workspaces };
}

/** The view-map counterpart of [`withWorkspaces`]: a `setViewField` that
 * changed nothing (re-picking the current tab, re-selecting the current pane)
 * returns the same map ref → the same state ref → no re-render. */
function withView(
  state: DeckState,
  viewByWs: Record<string, WorkspaceView>,
): DeckState {
  return viewByWs === state.viewByWs ? state : { ...state, viewByWs };
}

export function deckReducer(state: DeckState, action: DeckAction): DeckState {
  switch (action.type) {
    case "selectWorkspace": {
      const ws = state.workspaces.find((w) => w.id === action.id);
      // Nobody is IN an archived workspace — not a click, not a command, not
      // a deep link: restore it first. The one rule every door relies on.
      if (ws?.archived) return state;
      return { ...state, activeId: action.id };
    }
    case "createWorkspace": {
      const { workspace } = action;
      // An id is one live-deck slot. Allocation normally prevents a duplicate,
      // but the state owner enforces the invariant too so imported/programmatic
      // actions cannot make selectors ambiguous or one close remove two rows.
      if (state.workspaces.some((ws) => ws.id === workspace.id)) return state;
      return {
        ...state,
        workspaces: [...state.workspaces, workspace],
        activeId: workspace.id,
      };
    }
    case "addAgentPane": {
      const workspaces = addAgentPane(state.workspaces, action.id, action.pane);
      // The deck only adds the pane: what the person sees of it — the
      // selection, the maximize, the workspace on screen — is its landing's
      // (presentation/stage/landing), by who asked for it, written in the
      // same step by the deck's owner of the lifecycle's commands.
      const appended = workspaces
        .find((w) => w.id === action.id)
        ?.panes.some((p) => p.id === action.pane.id);
      if (!appended) return { ...state, workspaces };
      const ws = findWorkspace(workspaces, action.id);
      // A pane arriving WITH a session (journal resume) claims its record:
      // the reporter's later same-id re-report is a binding no-op, so this
      // is the transition that flips the row back to live.
      let journal = state.journal;
      if (ws && action.pane.session) {
        journal = withJournalEvent(
          journal,
          boundEventFor(ws, action.pane, action.pane.session),
        );
      }
      return { ...state, workspaces, journal };
    }
    case "updateWorkspace": {
      // A refused edit changes nothing: the caller learns why from the same
      // domain answer before it dispatches (deckActions).
      const result = updateWorkspace(state.workspaces, action.ref, action.patch);
      return result.ok ? withWorkspaces(state, result.workspaces) : state;
    }
    case "rememberModel":
      return withWorkspaces(state, rememberModel(state.workspaces, action.ref, action.agentType, action.choice));
    case "moveWorkspace":
      // moveWorkspace returns the same ref on a no-op move → skip the re-render.
      return withWorkspaces(
        state,
        moveWorkspace(state.workspaces, action.id, action.place),
      );
    case "closeAgent": {
      const { wsId, paneId } = action;
      const panes = state.workspaces.find((w) => w.id === wsId)?.panes;
      const closing = panes?.find((p) => p.id === paneId);
      const workspaces = closeAgent(state.workspaces, wsId, paneId);
      // Seal the pane's journal record in the SAME transition that removes
      // the pane — the row's title freezes to what the header showed.
      const journal = closing?.session
        ? withJournalEvent(state.journal, {
            e: "sealed",
            v: 1,
            wsId,
            sessionId: closing.session.id,
            title: action.sealTitle,
            at: action.at,
          })
        : state.journal;
      const view = state.viewByWs[wsId];
      let viewByWs = state.viewByWs;
      // Drop every maximize that no longer RESOLVES over the survivors — not
      // only the closed pane's. A key left on a now-solo team is masked
      // (solo never maximizes) but springs back on the NEXT added pane,
      // rendering it hidden and invisible.
      const survivorsWs = findWorkspace(workspaces, wsId);
      if (view?.focus !== undefined && survivorsWs) {
        viewByWs = setViewField(viewByWs, wsId, "focus", liveSpotlights(survivorsWs, view.focus));
      }
      // The highlight is not moved here: where it goes among the panes the
      // stage shows now is presentation's (`stage/selection.ts`), settled in
      // the same change by the deck's store.
      // Drop the closed pane from both hidden lists so it can't linger as a
      // stale chip/bar (the layout ignores stale ids at render, but the
      // stored lists are kept tidy here, mirroring the focus cleanup).
      viewByWs = unhidePaneView(viewByWs, wsId, "minimized", [paneId]);
      viewByWs = unhidePaneView(viewByWs, wsId, "suspendedTray", [paneId]);
      return { ...state, workspaces, viewByWs, journal };
    }
    case "closeWorkspace": {
      const workspaces = closeWorkspace(state.workspaces, action.id);
      const activeId = resolveActiveId(workspaces, state.activeId);
      // The whole view entry — focus, selection, dock, dock tab — goes with
      // the workspace in one drop.
      const { [action.id]: _closed, ...viewByWs } = state.viewByWs;
      // The workspace's journal goes with it, in the same drop.
      const journal = withJournalEvent(state.journal, {
        e: "wsDeleted",
        v: 1,
        wsId: action.id,
        at: action.at,
      });
      return { ...state, workspaces, activeId, viewByWs, journal };
    }
    case "archiveWorkspace": {
      const workspaces = archiveWorkspace(state.workspaces, action.id, action.at, action.panes, action.park);
      if (workspaces === state.workspaces) return state;
      // It leaves the strip at once, and the person lands on the first
      // visible workspace (or none). Its own view is kept whole for restore.
      const activeId = resolveActiveId(workspaces, state.activeId);
      return { ...state, workspaces, activeId };
    }
    case "settleArchive":
      return withWorkspaces(state, settleArchive(state.workspaces, action.id, action.warnings));
    case "restoreWorkspace": {
      const workspaces = restoreWorkspace(state.workspaces, action.id);
      if (workspaces === state.workspaces) return state;
      // Back where it was in the strip, and in front of the person.
      return { ...state, workspaces, activeId: action.id };
    }
    case "toggleFocus": {
      const { wsId, paneId } = action;
      const ws = findWorkspace(state.workspaces, wsId);
      if (!ws) return state;
      return withView(
        state,
        setViewField(state.viewByWs, wsId, "focus", toggledSpotlight(ws, state.viewByWs[wsId]?.focus, paneId)),
      );
    }
    case "toggleMinimize": {
      const { wsId, paneId } = action;
      const view = state.viewByWs[wsId];
      const current = view?.minimized ?? [];
      const isMinimized = current.includes(paneId);
      if (!isMinimized) {
        return withView(
          state,
          hidePaneView(state.viewByWs, wsId, paneId, "minimized"),
        );
      }
      // Restoring only takes it off the list: what else a pane brought back
      // changes — the selection, its grid's maximize — is the "back" of
      // presentation (`stage/unhide.ts`).
      return withView(state, unhidePaneView(state.viewByWs, wsId, "minimized", [paneId]));
    }
    case "restoreSuspendedPane":
      // Only the tray placement comes off — a manual minimize is its own
      // and stays; the rest of a "back" is presentation's (`stage/unhide.ts`).
      return withView(state, unhidePaneView(state.viewByWs, action.wsId, "suspendedTray", [action.paneId]));
    case "selectPane":
      return withView(
        state,
        setViewField(state.viewByWs, action.wsId, "select", action.paneId),
      );
    case "openTeam": {
      const { wsId, teamId } = action;
      const ws = state.workspaces.find((w) => w.id === wsId);
      if (!ws || !findTeam(ws, teamId)) return state;
      // Where the highlight lands on the team is presentation's
      // (`stage/selection.ts`), settled in the same change by the deck's
      // store. Every team keeps its own spotlight (`WorkspaceView.focus`):
      // the one this team was left with comes back, and the one just left
      // waits.
      return withView(state, setViewField(state.viewByWs, wsId, "teamOpen", teamId));
    }
    case "closeTeam":
      return withView(state, backToCards(state.viewByWs, action.wsId));
    case "toggleDock": {
      const open = state.viewByWs[action.wsId]?.dock ?? false;
      return withView(
        state,
        setViewField(state.viewByWs, action.wsId, "dock", open ? undefined : true),
      );
    }
    case "setDockTab":
      return withView(
        state,
        setViewField(state.viewByWs, action.wsId, "dockTab", action.tabId),
      );
    case "setFoldedEpics":
      // A workspace's view only while it is open on the deck; none folded
      // is no entry at all.
      if (!state.workspaces.some((ws) => ws.id === action.wsId)) return state;
      return withView(
        state,
        setViewField(state.viewByWs, action.wsId, "foldedEpics", action.uids.length > 0 ? action.uids : undefined),
      );
    case "setTasksBy":
      if (!state.workspaces.some((ws) => ws.id === action.wsId)) return state;
      return withView(state, setViewField(state.viewByWs, action.wsId, "tasksBy", action.by === "status" ? undefined : action.by));
    case "teamShown": {
      const teams = teamIdsOf(state.workspaces);
      if (!teams.has(action.teamId)) return state;
      const recentTeams = toFront(state.recentTeams, action.teamId, (id) => teams.has(id));
      return recentTeams === state.recentTeams ? state : { ...state, recentTeams };
    }
    case "setRecentTasks":
      if (!state.workspaces.some((ws) => ws.id === action.wsId)) return state;
      return withView(state, setViewField(state.viewByWs, action.wsId, "recentTasks", action.uids.length > 0 ? action.uids : undefined));
    case "setFoldedGroups": {
      // A team's entry only while the workspace has the team; the list of
      // all has its own whatever the teams.
      const ws = state.workspaces.find((one) => one.id === action.wsId);
      if (ws === undefined || (action.list !== ALL_TEAMS && !teamsOf(ws).some((team) => team.id === action.list))) return state;
      return withView(state, foldGroups(state.viewByWs, action.wsId, action.list, action.groups));
    }
    case "renamePane":
      return {
        ...state,
        workspaces: renamePane(
          state.workspaces,
          action.wsId,
          action.paneId,
          action.name,
        ),
      };
    case "setPaneAutoTitle":
      // The helper is a no-op (same array ref) for an unchanged/absent pane.
      return withWorkspaces(
        state,
        setPaneAutoTitle(state.workspaces, action.wsId, action.paneId, action.title),
      );
    case "identifyAssignments": {
      let changed = false;
      const workspaces = state.workspaces.map((ws) => {
        let touched = false;
        const panes = ws.panes.map((pane) => {
          const assignmentUuid = action.assignments[pane.id];
          if (assignmentUuid === undefined || pane.team.assignmentUuid !== undefined) return pane;
          touched = true;
          return { ...pane, team: { ...pane.team, assignmentUuid } };
        });
        if (!touched) return ws;
        changed = true;
        return { ...ws, panes };
      });
      return changed ? withWorkspaces(state, workspaces) : state;
    }
    case "settleRoster":
      // Same no-op contract. Whether the roster is a valid shape is decided
      // before the dispatch, by the role catalog — this rung only applies
      // it, whole.
      return withWorkspaces(
        state,
        settleRoster(state.workspaces, action.wsId, action.teamId, action.name, action.members),
      );
    case "hydrate":
      // deck.json knows nothing of the journal — keep the live slice (its
      // own hydration is the separate `hydrateJournal`, sequenced after).
      return workspaceIdsAreUnique(action.state.workspaces)
        ? { ...action.state, journal: state.journal }
        : state;
    case "clearPaneIdle":
      // clearPaneIdle returns the same ref for an absent/already-live pane, so
      // a re-fired revive effect causes no re-render.
      return withWorkspaces(
        state,
        clearPaneIdle(state.workspaces, action.wsId, action.paneId),
      );
    case "suspendPanes":
      // One change for the whole cohort — one snapshot, one save. The same
      // ref back for panes that are absent, already suspended or still
      // provisioning, so a repeated gesture re-renders nothing.
      return withWorkspaces(
        state,
        suspendPanes(state.workspaces, action.wsId, action.paneIds, action.at),
      );
        case "moveSuspendedToTray": {
      // Only a pane the suspend actually stopped goes to the tray: a refused
      // or never-made suspend leaves no marker, and so no tray entry.
      const pane = findPane(state.workspaces, action.wsId, action.paneId);
      if (pane?.idle?.reason !== "suspended") return state;
      return withView(
        state,
        hidePaneView(state.viewByWs, action.wsId, action.paneId, "suspendedTray"),
      );
    }
    case "requestPanesWake": {
      // The marker and the tray in ONE change: a pane that is rising and a
      // pane still shelved as suspended are never both true at once. Only
      // the panes the ask actually woke leave the tray — one in an archived
      // workspace stays down, and stays shelved.
      const workspaces = requestPanesWake(state.workspaces, action.wsId, action.paneIds);
      if (workspaces === state.workspaces) return state;
      const woken = action.paneIds.filter(
        (paneId) => findPane(workspaces, action.wsId, paneId)?.idle?.reason === "waking",
      );
      return {
        ...state,
        workspaces,
        viewByWs: unhidePaneView(state.viewByWs, action.wsId, "suspendedTray", woken),
      };
    }
    case "failPaneWake":
      return withWorkspaces(
        state,
        failPaneWake(state.workspaces, action.wsId, action.paneId),
      );
    case "parkPane":
      return withWorkspaces(
        state,
        parkPane(state.workspaces, action.wsId, action.paneId, action.reason),
      );
    case "resetPaneSession":
      return withWorkspaces(
        state,
        resetPaneSession(state.workspaces, action.wsId, action.paneId),
      );
    case "setPaneSession": {
      const { wsId, paneId, session } = action;
      const ws = findWorkspace(state.workspaces, wsId);
      const pane = ws && findPane(state.workspaces, wsId, paneId);
      // A same-id rebind leaves the PANE untouched — there is nothing to
      // change about it — but it is not a no-op for the JOURNAL. Boot demotes
      // every loaded `live` record to `closed`, and a restored pane resuming
      // its recorded session re-reports the SAME id; that re-report is the
      // only signal that the record is live again. Returning here on the
      // unchanged array skipped the `bound` below, so a running agent's row
      // stayed "Closed", dated at the boot instant, for the pane's whole life
      // — and `hydrateJournalSlice` documents the flip that never happened.
      const workspaces = setPaneSession(state.workspaces, wsId, paneId, session);
      if (!ws || !pane) return withWorkspaces(state, workspaces);
      let journal = state.journal;
      const prev = pane.session;
      if (prev && prev.id !== session?.id) {
        // The pane moved on (/clear, /new, start-new) — its old session is
        // history now, titled as the header showed at the switch.
        journal = withJournalEvent(journal, {
          e: "sealed",
          v: 1,
          wsId,
          sessionId: prev.id,
          title: action.sealTitle,
          at: action.at,
        });
      }
      if (session) {
        journal = withJournalEvent(
          journal,
          boundEventFor(ws, pane, session, action.transcriptPath),
        );
      }
      // Identity is still preserved for a genuine no-op — clearing a pane that
      // is already clear touches neither side.
      if (workspaces === state.workspaces && journal === state.journal) {
        return state;
      }
      return { ...state, workspaces, journal };
    }
    case "conversationRan": {
      const { paneId, sessionId, choice, at } = action;
      const ws = state.workspaces.find((w) => w.panes.some((p) => p.id === paneId));
      // Only of the conversation the pane is in: a late word of the one it
      // left is dropped, since a current one comes again on its own.
      if (!ws || findPane(state.workspaces, ws.id, paneId)?.session?.id !== sessionId) return state;
      const journal = withJournalEvent(state.journal, { e: "ran", v: 1, wsId: ws.id, sessionId, choice, at });
      return journal === state.journal ? state : { ...state, journal };
    }
    case "createTeam":
      return withWorkspaces(state, createTeam(state.workspaces, action.wsId, action.team));
    case "resolveTeamProvisioning":
      // Same ref when the team was dissolved mid-create — the late result of
      // a background create must not resurrect anything.
      return withWorkspaces(
        state,
        resolveTeamProvisioning(state.workspaces, action.wsId, action.teamId, {
          cwd: action.cwd,
          branch: action.branch,
        }),
      );
    case "setTeamProvisioningError":
      return withWorkspaces(
        state,
        setTeamProvisioningError(state.workspaces, action.wsId, action.teamId, action.error),
      );
    case "renameTeam":
      return withWorkspaces(
        state,
        renameTeam(state.workspaces, action.wsId, action.teamId, action.name),
      );
    case "joinTeam":
      return withWorkspaces(
        state,
        joinTeam(state.workspaces, action.wsId, action.paneId, action.teamId, action.role, action.roleId),
      );
    case "dissolveTeam": {
      const workspaces = dissolveTeam(state.workspaces, action.wsId, action.teamId);
      if (workspaces === state.workspaces) return state;
      // The open team going is the person's way back to the cards.
      const viewByWs =
        state.viewByWs[action.wsId]?.teamOpen === action.teamId
          ? backToCards(state.viewByWs, action.wsId)
          : state.viewByWs;
      return { ...state, workspaces, viewByWs: forgetTeamFolds(viewByWs, action.wsId, action.teamId) };
    }
    case "setWorkspacePluginSlot":
      if (
        state.workspaces.find((workspace) => workspace.id === action.wsId)
          ?.instance !== action.workspaceInstance
      ) {
        return state;
      }
      return withWorkspaces(
        state,
        setWorkspacePluginSlot(
          state.workspaces,
          action.wsId,
          action.pluginId,
          action.value,
        ),
      );
    case "hydrateJournal": {
      // A loaded key survives for a live workspace; one whose workspace is
      // gone is pruned — history goes with its workspace. No id a workspace
      // is created with this run can name a loaded key: ids are minted, never
      // reused.
      const keepWsIds = new Set(state.workspaces.map((w) => w.id));
      return {
        ...state,
        journal: hydrateJournalSlice(
          state.journal,
          action.records,
          keepWsIds,
          action.at,
        ),
      };
    }
    case "journalFlushed": {
      const journal = flushJournalTail(state.journal, action.count);
      return journal === state.journal ? state : { ...state, journal };
    }
  }
}
