/**
 * Who stands on the stage: the members of a team its grid lays out, the one
 * the person's keys go to, and whether a pane is in front of the person.
 *
 * The deck keeps why a pane is off its grid (`hiddenBy`) and which team is
 * open (`stagePanes`); what the stage makes of them is decided here, once.
 * Every reader that asks "who is on the stage" — the frame (`teamAsk`), the
 * shelf, the selection, the keyboard, the dock, the notification probe, the
 * chords, a pointer drag — asks here, so a rule the stage learns is never
 * one a reader forgets.
 */
import {
  hiddenBy,
  resolveFocus,
  stagePanes,
  type Pane,
  type PaneVisibilityView,
  type StageLevelView,
  type Workspace,
} from "../../domain/deck";

/** The panes on the grid: everything with no reason to be off it. The same
 * array back when nothing is hidden, so a render keyed on it stays put. */
export function visiblePanes(
  panes: Pane[],
  view: PaneVisibilityView | undefined,
): Pane[] {
  const live = panes.filter((pane) => hiddenBy(view, pane.id).length === 0);
  return live.length === panes.length ? panes : live;
}

/** Resolve the pane the UI is actually presenting as selected: the stored
 * selection while it is live, else the first live pane — but only when a
 * suspended-tray transition hid the stored selection, or one unambiguous
 * live pane is left. Any other stale selection resolves to none. */
export function resolveSelectedPaneId(
  panes: Pane[],
  view: PaneVisibilityView | undefined,
): string | undefined {
  const live = visiblePanes(panes, view);
  if (live.some((pane) => pane.id === view?.select)) return view?.select;
  if (view?.suspendedTray?.includes(view.select ?? "") || live.length === 1) {
    return live[0]?.id;
  }
  return undefined;
}

/**
 * Whether a pane BODY is rendered. Callers own the workspace/modal/overlay
 * half of visibility; this keeps DeckStage, notifications and dock context
 * on the same pane-placement decision.
 */
export function paneOnScreen(
  panes: Pane[],
  view: PaneVisibilityView | undefined,
  paneId: string,
): boolean {
  const live = visiblePanes(panes, view);
  if (!live.some((pane) => pane.id === paneId)) return false;
  const focused = resolveFocus(live, view?.focus);
  return focused === null || focused === paneId;
}

/** Whether a pane's BODY is in front of the person on this workspace's
 * stage: its team is the open one, and it is on that team's grid
 * (`paneOnScreen` over the slice). False at the cards level and for every
 * pane of a team that is not open — the notification probe's half of "on
 * screen"; the workspace/modal/overlay half is the caller's. */
export function paneInFront(
  ws: Pick<Workspace, "panes" | "teams">,
  view: (StageLevelView & PaneVisibilityView) | undefined,
  paneId: string,
): boolean {
  return paneOnScreen(stagePanes(ws, view), view, paneId);
}
