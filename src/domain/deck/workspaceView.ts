import { withoutSpotlight } from "./spotlights";
import { stagePanes } from "./stage";
import type { Workspace } from "./workspaces";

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
   * and merely are not laid out (`stage.ts`). `select` is always one of
   * the open team's members, or nothing — every writer that repairs it
   * repairs it within the slice. */
  teamOpen?: string;
  /** The epics whose tasks the Tasks list folds away on this workspace's
   * board, by uid — absent, every epic shows its tasks. Written whole by
   * the dialog (`epicFoldsAfterOn`, which drops the epics the board no
   * longer has); it leaves with the workspace. */
  foldedEpics?: readonly string[];
  /** The stored view's fields this build does not know (a newer
   * revision's) — kept so a save writes them back, never read. */
  extras?: Record<string, unknown>;
}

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

/** Add a pane to one hidden-placement set and move selection off hidden panes. */
export function hidePaneView(
  viewByWs: WorkspaceViewMap,
  workspaces: Workspace[],
  wsId: string,
  paneId: string,
  field: HiddenViewField,
): WorkspaceViewMap {
  const view = viewByWs[wsId];
  const current = view?.[field] ?? [];
  const next = current.includes(paneId) ? current : [...current, paneId];
  let result =
    next === current ? viewByWs : setViewField(viewByWs, wsId, field, next);
  result = setViewField(result, wsId, "focus", withoutSpotlight(view?.focus, paneId));
  const selected = view?.select;
  // Both placements hide a pane from the grid, so selection is repaired
  // against their union — the set this pane just joined, and the other one.
  const hidden = new Set([
    ...next,
    ...(field === "minimized"
      ? (view?.suspendedTray ?? [])
      : (view?.minimized ?? [])),
  ]);
  if (selected !== undefined && hidden.has(selected)) {
    // ...and within the open team: a pane of another team is not laid out,
    // so it can no more carry the highlight than a hidden one can.
    const workspace = workspaces.find((candidate) => candidate.id === wsId);
    const firstVisible = workspace
      ? stagePanes(workspace, view).find((pane) => !hidden.has(pane.id))?.id
      : undefined;
    result = setViewField(result, wsId, "select", firstVisible);
  }
  return result;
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

/** Give a workspace with no highlight one: the open team's first member.
 * Nothing at the cards level — no pane is in front of the person there. */
export function withDefaultSelection(
  viewByWs: WorkspaceViewMap,
  wsId: string,
  workspace: Workspace | undefined,
): WorkspaceViewMap {
  const first = workspace ? stagePanes(workspace, viewByWs[wsId])[0]?.id : undefined;
  if (viewByWs[wsId]?.select || !first) return viewByWs;
  return setViewField(viewByWs, wsId, "select", first);
}
