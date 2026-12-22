import { useEffect, useSyncExternalStore } from "react";
import { heldBoard, type HeldBoard } from "../../presentation/tasks/boardView";
import type { BoardFeed } from "./boardFeed";

/**
 * One workspace's board as the feed holds it, for a surface that only
 * reads it — the team cards, the panes' headers. Shown, the board is opened
 * while the boards are on. Null while no board of it is held: no workspace
 * to ask of, loading, unreadable, gone, or the boards off.
 */
export function useHeldBoard(feed: BoardFeed, workspaceId: string | null): HeldBoard | null {
  const view = useSyncExternalStore(feed.subscribe, () => (workspaceId === null ? null : feed.view(workspaceId)));
  useEffect(() => (workspaceId === null ? undefined : feed.watch(workspaceId)), [feed, workspaceId]);
  return heldBoard(view);
}
