import type { Deck } from "../useDeck";
import type { BoardFolds } from "./boardDialogParts";

/** Nothing folded: one value each, so the dialog's sets are not rebuilt each
 * render. */
const NO_EPICS: readonly string[] = [];
const NO_GROUPS: Readonly<Record<string, readonly string[]>> = {};

/** How the list of project `projectId`'s board is laid out — its view in the deck
 * — and its writes: the Tasks dialog groups and folds through it. With no
 * project it is by status with nothing folded, and nothing is written. */
export function useBoardFolds(deck: Pick<Deck, "viewByProject" | "setTasksBy" | "setFoldedEpics" | "setFoldedGroups">, projectId: string | null): BoardFolds {
  const view = projectId === null ? undefined : deck.viewByProject[projectId];
  return {
    by: view?.tasksBy ?? "status",
    onBy: (by) => {
      if (projectId !== null) deck.setTasksBy(projectId, by);
    },
    epics: view?.foldedEpics ?? NO_EPICS,
    onEpics: (uids) => {
      if (projectId !== null) deck.setFoldedEpics(projectId, uids);
    },
    groups: view?.foldedGroups ?? NO_GROUPS,
    onGroups: (list, groups) => {
      if (projectId !== null) deck.setFoldedGroups(projectId, list, groups);
    },
  };
}
