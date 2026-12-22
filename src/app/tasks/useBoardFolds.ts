import type { Deck } from "../useDeck";
import type { BoardFolds } from "./boardDialogParts";

/** Nothing folded: one value each, so the dialog's sets are not rebuilt each
 * render. */
const NO_EPICS: readonly string[] = [];
const NO_GROUPS: Readonly<Record<string, readonly string[]>> = {};

/** What is folded on workspace `wsId`'s board — its view in the deck — and
 * its writes: the Tasks dialog folds through it. With no workspace nothing
 * is folded, and nothing is written. */
export function useBoardFolds(deck: Pick<Deck, "viewByWs" | "setFoldedEpics" | "setFoldedGroups">, wsId: string | null): BoardFolds {
  const view = wsId === null ? undefined : deck.viewByWs[wsId];
  return {
    epics: view?.foldedEpics ?? NO_EPICS,
    onEpics: (uids) => {
      if (wsId !== null) deck.setFoldedEpics(wsId, uids);
    },
    groups: view?.foldedGroups ?? NO_GROUPS,
    onGroups: (teamId, groups) => {
      if (wsId !== null) deck.setFoldedGroups(wsId, teamId, groups);
    },
  };
}
