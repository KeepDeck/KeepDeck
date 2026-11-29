import type { DeckState } from "../domain/deck";
import { deckState, workspace } from "../domain/deck/reducer.testSupport";
import { seatOnRoot, type SeatedPane } from "../domain/deck/teams/testSupport";
import { createDeckStore, type DeckStore } from "./deckStore";

/** A deck holding one workspace, `ws-1`, with exactly these panes — the
 * shape the report lanes and channels are asked about; a pane that names no
 * seat runs on its root team. */
export const deckStateOf = (panes: SeatedPane[]): DeckState => {
  const { teams: _none, ...bare } = workspace("ws-1", []);
  return deckState({ workspaces: [seatOnRoot({ ...bare, panes })] });
};

/** The real store over that deck. */
export const deckStoreOf = (panes: SeatedPane[]): DeckStore =>
  createDeckStore(deckStateOf(panes));
