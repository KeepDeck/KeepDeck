import { deckCancelsDrag } from "../presentation/dragCancel";
import type { DragManager } from "../ui/dragManager";
import type { DeckWatch } from "./deckStore";

/** End `drags`' pointer drag when the deck changes what it stands on, until
 * the stop it answers. Each change of the deck is weighed against the deck
 * just before it — the store tells every change as it lands, so neighbouring
 * snapshots are all the rule needs — and which change ends a drag is
 * `deckCancelsDrag`'s to say. */
export function cancelDragOnDeck(deck: DeckWatch, drags: Pick<DragManager, "current" | "cancel">): () => void {
  let before = deck.getSnapshot();
  return deck.subscribe(() => {
    const after = deck.getSnapshot();
    const held = drags.current();
    if (held && deckCancelsDrag(before, after, held.tiles)) drags.cancel("deck");
    before = after;
  });
}
