import { describe, expect, it } from "vitest";
import type { Outcome } from "../../ipc/generated/arrangement/Outcome";
import { deckWith } from "../../presentation/deckSteps.test-support";
import { afterMoveOn } from "../../presentation/stage/afterMove";
import { stageDeck } from "../deckWrites.test-support";

/** Every outcome that moved no tile by its header. */
const noMove: [string, Outcome][] = [
  ["refused: no room", { kind: "refused", refusal: { kind: "noRoom" } }],
  ["refused: the pair gone", { kind: "refused", refusal: { kind: "pairGone" } }],
  ["unchanged", { kind: "unchanged" }],
  ["undone", { kind: "undone", unhide: [] }],
  ["the even grid applied", { kind: "applied", step: { kind: "evenGrid" } }],
  ["lead + others applied", { kind: "applied", step: { kind: "leadOthers", lead: "pane-3" } }],
  ["a resize applied", { kind: "applied", step: { kind: "resized" } }],
  ["a minimize applied", { kind: "applied", step: { kind: "minimized", panes: ["pane-3"] } }],
];

describe("afterMoveOn", () => {
  it.each([
    ["moved beside another", { kind: "moved", pane: "pane-3" }],
    ["swapped with another", { kind: "swapped", pane: "pane-3" }],
  ] as const)("gives the keyboard to the tile %s, away from the one that held it", async (_, step) => {
    const deck = stageDeck(deckWith({ select: "pane-1" }));

    await deck.write((steps) => afterMoveOn(steps, "ws-1", { kind: "applied", step }));

    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-3" });
  });

  it.each(noMove)("leaves the keyboard where it is after %s", async (_, outcome) => {
    const deck = stageDeck(deckWith({ select: "pane-1" }));
    const before = deck.getSnapshot();

    await deck.write((steps) => afterMoveOn(steps, "ws-1", outcome));

    expect(deck.getSnapshot()).toBe(before);
  });
});
