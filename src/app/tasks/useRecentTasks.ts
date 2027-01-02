import { useEffect, useRef } from "react";
import type { HeldBoard } from "../../presentation/tasks/boardView";
import { OPENED_AFTER_MS, recentAfter } from "../../presentation/tasks/recentTasks";
import type { Deck } from "../useDeck";

/** The tasks opened last on a project's board (its view's, kept by the
 * deck), and the write of a new list. */
export interface RecentTasks {
  uids: readonly string[];
  onChange(uids: readonly string[]): void;
}

const NONE: readonly string[] = [];

/** Project `projectId`'s, in the deck; with no project there are none, and
 * nothing is written. */
export function useRecentTasks(deck: Pick<Deck, "viewByProject" | "setRecentTasks">, projectId: string | null): RecentTasks {
  return {
    uids: (projectId === null ? undefined : deck.viewByProject[projectId]?.recentTasks) ?? NONE,
    onChange: (uids) => {
      if (projectId !== null) deck.setRecentTasks(projectId, uids);
    },
  };
}

/** Counts the task on screen, `openUid`, as opened once it stayed open, by
 * whatever way it came there. */
export function useCountOpened(recent: RecentTasks, openUid: string | null, board: HeldBoard | null): void {
  const now = useRef({ recent, board });
  useEffect(() => {
    now.current = { recent, board };
  });
  useEffect(() => {
    if (openUid === null) return;
    const timer = setTimeout(() => {
      const { recent: kept, board: held } = now.current;
      if (held === null) return;
      const next = recentAfter(kept.uids, openUid, held);
      if (next !== kept.uids) kept.onChange(next);
    }, OPENED_AFTER_MS);
    return () => clearTimeout(timer);
  }, [openUid]);
}
