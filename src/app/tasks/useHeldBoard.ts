import { useEffect, useSyncExternalStore } from "react";
import { heldBoard, type HeldBoard } from "../../presentation/tasks/boardView";
import type { BoardFeed } from "./boardFeed";

/**
 * One workspace's board as the feed holds it, for a surface that only
 * reads it — the team cards, the panes' headers. Shown, the board is opened
 * once the boards are. Null while no board of it is held: no workspace to
 * ask of, loading, unreadable, gone, or the boards not open.
 */
export function useHeldBoard(feed: BoardFeed, workspaceId: string | null): HeldBoard | null {
  const view = useSyncExternalStore(feed.subscribe, () => (workspaceId === null ? null : feed.view(workspaceId)));
  useEffect(() => (workspaceId === null ? undefined : feed.watch(workspaceId)), [feed, workspaceId]);
  return heldBoard(view);
}
