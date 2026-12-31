import { useSyncExternalStore } from "react";
import type { PaneActivity } from "../domain/status";
import type { AgentStatusTracker } from "./agentStatusTracker";

export type PaneActivitySource = Pick<AgentStatusTracker, "subscribe" | "activityRevision" | "getActivities">;

/**
 * Every pane's live activity, as ONE subscription for whatever surface asks
 * — the strip takes it for its whole column rather than a subscriber per row,
 * which is the shape a list of workspaces holding lists of teams would
 * otherwise grow into.
 *
 * The snapshot is keyed by pane and stable between edges, so a caller's memo
 * recomputes only when an edge actually lands. What the panes MEAN for a
 * workspace's row is decided in `presentation/stripView`: this hook carries
 * the facts and ranks nothing.
 */
export function usePaneActivities(
  statusTracker: PaneActivitySource,
): ReadonlyMap<string, PaneActivity> {
  // React checks the store on every signal, even when it batches renders.
  // Read the immutable map synchronously in the same render as its revision.
  useSyncExternalStore(statusTracker.subscribe, statusTracker.activityRevision);
  return statusTracker.getActivities();
}
