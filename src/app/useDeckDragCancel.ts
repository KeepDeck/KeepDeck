import { useEffect } from "react";
import { deckCancelsDrag } from "../presentation/dragCancel";
import { useDragManager } from "../ui/dragManager";
import type { DeckWatch } from "./deckStore";

/** End the app's pointer drag when the deck changes what it stands on. Each
 * change of the deck is weighed against the deck just before it — the store
 * tells every change as it lands, so neighbouring snapshots are all the rule
 * needs — and which change ends a drag is `deckCancelsDrag`'s to say. */
export function useDeckDragCancel(deck: DeckWatch): void {
  const drags = useDragManager();
  useEffect(() => {
    let before = deck.getSnapshot();
    return deck.subscribe(() => {
      const after = deck.getSnapshot();
      const held = drags.current();
      if (held && deckCancelsDrag(before, after, held.tiles)) drags.cancel("deck");
      before = after;
    });
  }, [deck, drags]);
}
