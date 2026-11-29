/**
 * The words for what the person is told about how the stored deck was read
 * — one function for the family, so every surface that says it says the
 * same thing.
 */
import type { DeckNotice } from "../domain/deck";
import { DECK_OLDEST_READ } from "../domain/migrations";

export function deckNoticeWords(notice: DeckNotice): { title: string; body: string } {
  switch (notice.kind) {
    case "tooOld":
      // Honest about what follows: the file is kept as it was, but the next
      // ordinary launch lets go of what KeepDeck keeps for workspaces the
      // deck no longer names — putting the old file back later does not
      // bring those back. Task boards are kept.
      return {
        title: "Deck too old to open",
        body:
          `This deck was saved by an older KeepDeck (deck version ${notice.version}); ` +
          `this one opens deck version ${DECK_OLDEST_READ} and later. ` +
          "The file was set aside unchanged next to deck.json, and KeepDeck started with no workspaces. " +
          "Task boards are kept. On the next launch KeepDeck lets go of what it keeps for the workspaces " +
          "that are gone: their MCP servers, skills, plugin data and the files it placed in their folders.",
      };
  }
}
