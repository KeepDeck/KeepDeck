import { describe, expect, it } from "vitest";
import type { Outcome } from "../../ipc/generated/arrangement/Outcome";
import { keyboardAfterMove } from "./afterMove";
import type { ShapeResult } from "./afterShape";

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
