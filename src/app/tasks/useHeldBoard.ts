import { useEffect, useSyncExternalStore } from "react";
import { heldBoard, type HeldBoard } from "../../presentation/tasks/boardView";
import type { BoardFeed } from "./boardFeed";

/**
 * One project's board as the feed holds it, for a surface that only
 * reads it — the team cards, the panes' headers. Shown, the board is opened
 * once the boards are. Null while no board of it is held: no project to
 * ask of, loading, unreadable, gone, or the boards not open.
 */
export function useHeldBoard(feed: BoardFeed, projectId: string | null): HeldBoard | null {
  const view = useSyncExternalStore(feed.subscribe, () => (projectId === null ? null : feed.view(projectId)));
  useEffect(() => (projectId === null ? undefined : feed.watch(projectId)), [feed, projectId]);
  return heldBoard(view);
}
