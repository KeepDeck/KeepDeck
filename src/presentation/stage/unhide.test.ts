import { describe, expect, it } from "vitest";
import type { WorkspaceView } from "../../domain/deck";
import { deckWith, stepsOn } from "../deckSteps.test-support";
import { endMaximizeOn, unhideOn } from "./unhide";

/** pane-2 off the grid by each reason alone, and by both at once — as a
 * suspend from the grid leaves it. */
const offTheGrid: [string, WorkspaceView][] = [
  ["minimized", { minimized: ["pane-2"] }],
  ["suspendedTray", { suspendedTray: ["pane-2"] }],
  ["both reasons", { minimized: ["pane-2"], suspendedTray: ["pane-2"] }],
];

describe("unhideOn", () => {
  it.each(offTheGrid)(
    "takes a pane hidden by %s back with the keyboard: every reason off, the pane selected, its grid's maximize ended",
    (_, hidden) => {
      // pane-1 maximized over pane-3: a maximized OTHER pane would keep the
      // one brought back hidden the moment its chip goes.
      const deck = deckWith({ select: "pane-1", focus: ["pane-1"], ...hidden });

      unhideOn(stepsOn(deck), "ws-1", "pane-2", "take");

      expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-2" });
    },
  );

  it("ends a maximize a grid of one masked, read once the pane is back beside it", () => {
    // focus names pane-1, but it stands alone: the stage shows no maximize
    // — until pane-2 is back beside it, when it would spring up over it.
    const deck = deckWith({ select: "pane-1", focus: ["pane-1"], minimized: ["pane-2", "pane-3"] });

    unhideOn(stepsOn(deck), "ws-1", "pane-2", "take");

    expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-2", minimized: ["pane-3"] });
  });

  it("ends its own team's maximize only: another team's spotlight stays", () => {
    // pane-2 on team-2, holding team-2's spotlight; team-1 maximized on
    // pane-1 while pane-3 is minimized.
    const deck = deckWith({ select: "pane-1", focus: ["pane-1", "pane-2"], minimized: ["pane-3"] }, true);

    unhideOn(stepsOn(deck), "ws-1", "pane-3", "take");

    expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-3", focus: ["pane-2"] });
  });

  it.each(offTheGrid)(
    "brings a pane hidden by %s back without the keyboard: the selection where it was, the maximize ended",
    (_, hidden) => {
      const deck = deckWith({ select: "pane-1", focus: ["pane-1"], ...hidden });

      unhideOn(stepsOn(deck), "ws-1", "pane-2", "leave");

      expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-1" });
    },
  );

  it.each(["take", "leave"] as const)("changes nothing of a pane on the grid already (%s)", (keyboard) => {
    // The maximize stands: nothing came back for it to hide.
    const deck = deckWith({ select: "pane-1", focus: ["pane-1"] });
    const before = deck.getSnapshot();

    unhideOn(stepsOn(deck), "ws-1", "pane-2", keyboard);

    expect(deck.getSnapshot()).toBe(before);
  });
});

describe("endMaximizeOn", () => {
  it("ends the maximize up on the team's grid", () => {
    const deck = deckWith({ select: "pane-1", focus: ["pane-1"] });

    endMaximizeOn(stepsOn(deck), "ws-1", "team-1");

    expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-1" });
  });

  it.each<[string, WorkspaceView]>([
    ["none is up", { select: "pane-1" }],
    ["a grid of one shows none", { select: "pane-1", focus: ["pane-1"], minimized: ["pane-2", "pane-3"] }],
  ])("changes nothing when %s", (_, view) => {
    const deck = deckWith(view);
    const before = deck.getSnapshot();

    endMaximizeOn(stepsOn(deck), "ws-1", "team-1");

    expect(deck.getSnapshot()).toBe(before);
  });
});
