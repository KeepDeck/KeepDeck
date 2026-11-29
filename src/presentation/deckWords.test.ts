import { describe, expect, it } from "vitest";
import { deckNoticeWords } from "./deckWords";

describe("deckNoticeWords", () => {
  it("says a too-old deck was set aside, which version it was, and which this build opens", () => {
    expect(deckNoticeWords({ kind: "tooOld", version: 9 })).toEqual({
      title: "Deck too old to open",
      body:
        "This deck was saved by an older KeepDeck (deck version 9); this one opens deck version 11 and later. " +
        "The file was set aside unchanged next to deck.json, and KeepDeck started with no workspaces. " +
        "Task boards are kept. On the next launch KeepDeck lets go of what it keeps for the workspaces " +
        "that are gone: their MCP servers, skills, plugin data and the files it placed in their folders.",
    });
  });
});
