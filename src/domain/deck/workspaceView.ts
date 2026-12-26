import { withoutSpotlight } from "./spotlights";

/** One workspace's sparse persisted and session-only UI state. */
export interface WorkspaceView {
  /** The maximize spotlight of each team, by pane id — at most one per
   * team (`spotlights.ts`, every writer's one home). */
  focus?: readonly string[];
  select?: string;
  dock?: boolean;
  dockTab?: string;
  /** Manual minimize placement. Ignored by List layout. */
  minimized?: string[];
  /** Placement produced by suspend-to-tray. Applies in either layout. */
  suspendedTray?: string[];
  /** The team the stage has open, by id; absent at the cards level. A
   * LEVEL, not a hide reason: the panes of every other team stay mounted
   * and merely are not laid out (`stage.ts`). After a transition that
   * moves who the stage shows, `select` is one of the panes it shows, or
   * nothing — presentation's settling (`stage/selection.ts`). */
  teamOpen?: string;
  /** The tasks whose subtasks the Tasks list by parent folds away on this
   * workspace's board, by uid; the list by status folds none by them. They
   * leave with the workspace. */
  foldedEpics?: readonly string[];
  /** What the Tasks list on this workspace's board is grouped by; absent, by
   * status. */
  tasksBy?: Exclude<TasksBy, "status">;
  /** The status groups the Tasks list folds away on each team's board, by
   * team id, by the codes the board names them — a team absent until the
   * person folds or unfolds one there. An entry leaves with its team. The
   * list of all teams has its own, by `ALL_TEAMS`. */
  foldedGroups?: Readonly<Record<string, readonly string[]>>;
  /** The tasks opened last on this workspace's board, by uid, the latest
   * first; absent, none was. Written whole by the dialog (`recentAfter`). */
  recentTasks?: readonly string[];
  /** The stored view's fields this build does not know (a newer
   * revision's) — kept so a save writes them back, never read. */
  extras?: Record<string, unknown>;
}

/** What the Tasks list is grouped by: the tasks' statuses, or what each is
 * under. */
export type TasksBy = "status" | "parent";

/** What the list of every team's tasks is kept by where a team's own is by
 * its id: no team has it for an id (`mintTeamId`). */
export const ALL_TEAMS = "all";

export type WorkspaceViewMap = Record<string, WorkspaceView>;
type HiddenViewField = "minimized" | "suspendedTray";

function isEmptyView(view: WorkspaceView): boolean {
  return (
    view.focus === undefined &&
    view.select === undefined &&
    view.dock === undefined &&
    view.dockTab === undefined &&
    view.minimized === undefined &&
    view.suspendedTray === undefined &&
    view.teamOpen === undefined &&
    view.foldedEpics === undefined &&
    view.foldedGroups === undefined &&
    view.tasksBy === undefined &&
    view.recentTasks === undefined &&
    view.extras === undefined
  );
}

/** The view back at a workspace's team cards: no team open, and nothing
 * highlighted — the cards level has no pane to highlight. The spotlights
 * are kept: each team's comes back when that team is opened again. */
export function backToCards(viewByWs: WorkspaceViewMap, wsId: string): WorkspaceViewMap {
  return setViewField(setViewField(viewByWs, wsId, "teamOpen", undefined), wsId, "select", undefined);
}

/** Set one sparse field while preserving identity for a no-op. */
export function setViewField<K extends keyof WorkspaceView>(
  viewByWs: WorkspaceViewMap,
  wsId: string,
  field: K,
  value: WorkspaceView[K] | undefined,
): WorkspaceViewMap {
  const current = viewByWs[wsId];
  if ((current?.[field] ?? undefined) === value) return viewByWs;
  const next: WorkspaceView = { ...current };
  if (value === undefined) delete next[field];
  else next[field] = value;
  if (isEmptyView(next)) {
    const { [wsId]: _emptied, ...rest } = viewByWs;
    return rest;
  }
  return { ...viewByWs, [wsId]: next };
}

/** The folded groups of one team's board, by its id, or of the list of all,
 * as the person left them. Folding nothing is a choice too, and is kept. */
export function foldGroups(viewByWs: WorkspaceViewMap, wsId: string, list: string, groups: readonly string[]): WorkspaceViewMap {
  return setViewField(viewByWs, wsId, "foldedGroups", { ...viewByWs[wsId]?.foldedGroups, [list]: groups });
}

/** The view once a team is gone: what it kept of that team goes too. */
export function forgetTeamFolds(viewByWs: WorkspaceViewMap, wsId: string, teamId: string): WorkspaceViewMap {
  const { [teamId]: gone, ...rest } = viewByWs[wsId]?.foldedGroups ?? {};
  if (gone === undefined) return viewByWs;
  return setViewField(viewByWs, wsId, "foldedGroups", Object.keys(rest).length > 0 ? rest : undefined);
}

/** Add a pane to one hidden-placement set, and end the maximize it held.
 * Where the highlight goes once the pane is off the grid is presentation's
 * (`stage/selection.ts`), settled in the same change by the deck's store. */
export function hidePaneView(
  viewByWs: WorkspaceViewMap,
  wsId: string,
  paneId: string,
  field: HiddenViewField,
): WorkspaceViewMap {
  const view = viewByWs[wsId];
  const current = view?.[field] ?? [];
  const next = current.includes(paneId) ? current : [...current, paneId];
  const result =
    next === current ? viewByWs : setViewField(viewByWs, wsId, field, next);
  return setViewField(result, wsId, "focus", withoutSpotlight(view?.focus, paneId));
}

/** Take `paneIds` off one hidden-placement list — the inverse of
 * [`hidePaneView`], for a pane that leaves the deck and for one that wakes
 * out of the suspended tray. The other list is never touched: a pane the
 * person minimized stays minimized whatever woke it. The highlight is left
 * as it is: the stage's `resolveSelectedPaneId` reads it against what is on
 * the grid. The SAME map when none of them was on the list. */
export function unhidePaneView(
  viewByWs: WorkspaceViewMap,
  wsId: string,
  field: HiddenViewField,
  paneIds: readonly string[],
): WorkspaceViewMap {
  const current = viewByWs[wsId]?.[field];
  if (!current?.some((id) => paneIds.includes(id))) return viewByWs;
  const next = current.filter((id) => !paneIds.includes(id));
  return setViewField(viewByWs, wsId, field, next.length > 0 ? next : undefined);
}
