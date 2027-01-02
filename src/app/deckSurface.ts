import type { ProjectView } from "../domain/deck";
import { createDeckActions } from "./deckActions";
import type { DeckStore } from "./deckStore";
import type { Deck } from "./useDeck";

const EMPTY_VIEW: ProjectView = {};

/** Read the current plain application surface over a deck store. */
export function readDeck(store: DeckStore): Deck {
  const state = store.getSnapshot();
  return {
    ...state,
    viewOf: (projectId: string): ProjectView =>
      state.viewByProject[projectId] ?? EMPTY_VIEW,
    ...createDeckActions(store),
  };
}
