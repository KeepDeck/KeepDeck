import { describe, expect, it } from "vitest";
import type { Outcome } from "../../ipc/generated/arrangement/Outcome";
import { deckWith, stepsOn } from "../deckSteps.test-support";
import { afterMoveOn, keyboardAfterMove } from "./afterMove";
import type { ShapeResult } from "./afterShape";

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
  ] as const)("gives the keyboard to the tile %s, away from the one that held it", (_, step) => {
    const deck = deckWith({ select: "pane-1" });

    afterMoveOn(stepsOn(deck), "ws-1", { kind: "applied", step });

    expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-3" });
  });

  it.each(noMove)("leaves the keyboard where it is after %s", (_, outcome) => {
    const deck = deckWith({ select: "pane-1" });
    const before = deck.getSnapshot();

    afterMoveOn(stepsOn(deck), "ws-1", outcome);

    expect(deck.getSnapshot()).toBe(before);
  });
});

describe("keyboardAfterMove", () => {
  const moved: Outcome = { kind: "applied", step: { kind: "moved", pane: "pane-3" } };

  it.each<[string, Outcome]>([
    ["moved beside another", moved],
    ["swapped with another", { kind: "applied", step: { kind: "swapped", pane: "pane-3" } }],
  ])("asks the keyboard for the tile %s once the view after it is written", (_, outcome) => {
    if (outcome.kind === "refused") throw new Error("a written outcome");
    expect(keyboardAfterMove({ kind: "done", outcome })).toBe("pane-3");
  });

  it.each<[string, ShapeResult | null]>([
    ["nothing asked", null],
    ["no answer", { kind: "unanswered" }],
    ["a refusal", { kind: "refused", refusal: { kind: "noRoom" } }],
    ["the runtime gone", { kind: "gone" }],
    ["the view after it not written", { kind: "failed", fault: { kind: "unreachable" }, outcome: { kind: "applied", step: { kind: "moved", pane: "pane-3" } } }],
    ["no move written", { kind: "done", outcome: { kind: "unchanged" } }],
    ["another change written", { kind: "done", outcome: { kind: "applied", step: { kind: "resized" } } }],
  ])("asks it for none after %s", (_, result) => {
    expect(keyboardAfterMove(result)).toBeNull();
  });
});
