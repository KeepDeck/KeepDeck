import type { WorkspaceView } from "./workspaceView";
import { keyList } from "../json";

/** The view fields that determine whether a pane body participates in layout. */
export type PaneVisibilityView = Pick<
  WorkspaceView,
  "focus" | "select" | "minimized" | "suspendedTray"
>;

/**
 * Why a pane is off the grid: minimized by hand, or placed in the tray by a
 * suspend. Each is a list on the view and comes off by its own action, and a
 * pane can carry both after a suspend from the grid. The maximize spotlight
 * is deliberately NOT a reason: it hides nothing from layout — every live
 * pane stays a participant and is merely covered on render — and calling it
 * one would hand `resolveFocus` a single pane and lose the maximize.
 */
export type HideReason = "minimized" | "suspendedTray";

/** Every reason, in the order they are reported — and removed. Exhaustive by
 * construction: a reason added to the union without an entry here fails to
 * compile, where a plain array would have let the layout go on showing the
 * pane the new list hides. Minimized first on purpose: a pane carrying both is
 * shelved for the last one reported — the tray restore, the transition that
 * knows how to wake it (`trayChips`). */
const HIDE_REASONS = { minimized: true, suspendedTray: true } satisfies Record<HideReason, true>;
const REASONS_IN_ORDER: readonly HideReason[] = keyList<typeof HIDE_REASONS>()(["minimized", "suspendedTray"]);

// The same immutable view lists are queried for every pane in a frame.
const listed = new WeakMap<readonly string[], ReadonlySet<string>>();
export function listsPane(ids: readonly string[] | undefined, paneId: string): boolean {
  if (!ids?.length) return false;
  let index = listed.get(ids);
  if (!index) {
    index = new Set(ids);
    listed.set(ids, index);
  }
  return index.has(paneId);
}

/** Every reason `paneId` is off the grid; empty when it is on it. The one
 * reading of the view's two lists: the layout keeps a pane with no reason,
 * and a reveal removes each reason it finds by that reason's own action. */
export function hiddenBy(
  view: Pick<WorkspaceView, HideReason> | undefined,
  paneId: string,
): readonly HideReason[] {
  return REASONS_IN_ORDER.filter((reason) => listsPane(view?.[reason], paneId));
}
