import { useCallback, useRef, useSyncExternalStore } from "react";
import type { Workspace } from "../domain/deck";
import type { PaneActivity } from "../domain/status";
import { needsYouRows, type NeedsYouAgent, type NeedsYouRow } from "../presentation/needsYouView";
import { heldBoard } from "../presentation/tasks/boardView";
import type { BoardFeed } from "./tasks/boardFeed";

/**
 * The agents that need the person, each with the task it is on. The boards
 * are read as the feed holds them and none is opened for it: a row of a
 * workspace whose board nobody opened names no task. The rows stay the same
 * object until one of them says something else, so a board's change draws
 * the app again only when a row changed.
 */
export function useNeedsYouRows(
  feed: Pick<BoardFeed, "view" | "subscribe">,
  workspaces: readonly Workspace[],
  activities: ReadonlyMap<string, PaneActivity>,
  agents: readonly NeedsYouAgent[],
): readonly NeedsYouRow[] {
  const kept = useRef<readonly NeedsYouRow[]>([]);
  const read = useCallback(() => {
    const rows = needsYouRows(workspaces, activities, agents, (ws) => heldBoard(feed.view(ws)));
    if (JSON.stringify(rows) !== JSON.stringify(kept.current)) kept.current = rows;
    return kept.current;
  }, [feed, workspaces, activities, agents]);
  return useSyncExternalStore(feed.subscribe, read);
}
