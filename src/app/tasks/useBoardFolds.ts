import type { Deck } from "../useDeck";
import type { BoardFolds } from "./boardDialogParts";

/** Nothing folded: one value each, so the dialog's sets are not rebuilt each
 * render. */
const NO_EPICS: readonly string[] = [];
const NO_GROUPS: Readonly<Record<string, readonly string[]>> = {};

/** How the list of workspace `wsId`'s board is laid out — its view in the deck
 * — and its writes: the Tasks dialog groups and folds through it. With no
 * workspace it is by status with nothing folded, and nothing is written. */
export function useBoardFolds(deck: Pick<Deck, "viewByWs" | "setTasksBy" | "setFoldedEpics" | "setFoldedGroups">, wsId: string | null): BoardFolds {
  const view = wsId === null ? undefined : deck.viewByWs[wsId];
  return {
    by: view?.tasksBy ?? "status",
    onBy: (by) => {
      if (wsId !== null) deck.setTasksBy(wsId, by);
    },
    epics: view?.foldedEpics ?? NO_EPICS,
    onEpics: (uids) => {
      if (wsId !== null) deck.setFoldedEpics(wsId, uids);
    },
    groups: view?.foldedGroups ?? NO_GROUPS,
    onGroups: (list, groups) => {
      if (wsId !== null) deck.setFoldedGroups(wsId, list, groups);
    },
  };
}
