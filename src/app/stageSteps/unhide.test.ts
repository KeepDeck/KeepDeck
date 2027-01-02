import { describe, expect, it } from "vitest";
import type { ProjectView } from "../../domain/deck";
import { deckWith } from "../../presentation/deckSteps.test-support";
import { stageDeck } from "../deckWrites.test-support";
import { endMaximizeOn, flipSpotlightOn, keepOn, settleLoneLoanOn, unhideOn } from "../../presentation/stage/unhide";

/** pane-2 off the grid by each reason alone, and by both at once — as a
 * suspend from the grid leaves it. */
const offTheGrid: [string, ProjectView][] = [
  ["minimized", { minimized: ["pane-2"] }],
  ["suspendedTray", { suspendedTray: ["pane-2"] }],
  ["both reasons", { minimized: ["pane-2"], suspendedTray: ["pane-2"] }],
];

describe("unhideOn", () => {
  it.each(offTheGrid)(
    "takes a pane hidden by %s back with the keyboard: every reason off, the pane selected, its grid's maximize ended",
    async (_, hidden) => {
      // pane-1 maximized over pane-3: a maximized OTHER pane would keep the
      // one brought back hidden the moment its chip goes.
      const deck = stageDeck(deckWith({ select: "pane-1", focus: ["pane-1"], ...hidden }));

      await deck.write((steps) => unhideOn(steps, "ws-1", "pane-2", "take"));

      expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-2" });
    },
  );

  it("ends a maximize a grid of one masked, read once the pane is back beside it", async () => {
    // focus names pane-1, but it stands alone: the stage shows no maximize
    // — until pane-2 is back beside it, when it would spring up over it.
    const deck = stageDeck(deckWith({ select: "pane-1", focus: ["pane-1"], minimized: ["pane-2", "pane-3"] }));

    await deck.write((steps) => unhideOn(steps, "ws-1", "pane-2", "take"));

    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-2", minimized: ["pane-3"] });
  });

  it("ends its own team's maximize only: another team's spotlight stays", async () => {
    // pane-2 on team-2, holding team-2's spotlight; team-1 maximized on
    // pane-1 while pane-3 is minimized.
    const deck = stageDeck(deckWith({ select: "pane-1", focus: ["pane-1", "pane-2"], minimized: ["pane-3"] }, true));

    await deck.write((steps) => unhideOn(steps, "ws-1", "pane-3", "take"));

    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-3", focus: ["pane-2"] });
  });

  it.each(offTheGrid)(
    "brings a pane hidden by %s back without the keyboard: the selection where it was, the maximize ended",
    async (_, hidden) => {
      const deck = stageDeck(deckWith({ select: "pane-1", focus: ["pane-1"], ...hidden }));

      await deck.write((steps) => unhideOn(steps, "ws-1", "pane-2", "leave"));

      expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-1" });
    },
  );

  it.each(["take", "leave"] as const)("changes nothing of a pane on the grid already (%s)", async (keyboard) => {
    // The maximize stands: nothing came back for it to hide.
    const deck = stageDeck(deckWith({ select: "pane-1", focus: ["pane-1"] }));
    const before = deck.getSnapshot();

    await deck.write((steps) => unhideOn(steps, "ws-1", "pane-2", keyboard));

    expect(deck.getSnapshot()).toBe(before);
  });
});

describe("endMaximizeOn", () => {
  it("ends the maximize up on the team's grid", async () => {
    const deck = stageDeck(deckWith({ select: "pane-1", focus: ["pane-1"] }));

    await deck.write((steps) => endMaximizeOn(steps, "ws-1", "team-1"));

    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-1" });
  });

  it.each<[string, ProjectView]>([
    ["none is up", { select: "pane-1" }],
    ["a grid of one shows none", { select: "pane-1", focus: ["pane-1"], minimized: ["pane-2", "pane-3"] }],
  ])("changes nothing when %s", async (_, view) => {
    const deck = stageDeck(deckWith(view));
    const before = deck.getSnapshot();

    await deck.write((steps) => endMaximizeOn(steps, "ws-1", "team-1"));

    expect(deck.getSnapshot()).toBe(before);
  });
});

describe("a member on loan to the maximize", () => {
  /** pane-3 off the grid by each reason, yet on loan to team-1's maximize,
   * and selected. */
  const loans: [string, ProjectView][] = [
    ["minimized", { minimized: ["pane-3"] }],
    ["suspendedTray", { suspendedTray: ["pane-3"] }],
    ["both reasons", { minimized: ["pane-3"], suspendedTray: ["pane-3"] }],
  ];

  it.each(loans)("is kept on the stage (keepOn) when hidden by %s: every reason off, the maximize as it is", async (_, hidden) => {
    const deck = stageDeck(deckWith({ select: "pane-3", focus: ["pane-3"], ...hidden }));

    await deck.write((steps) => keepOn(steps, "ws-1", "pane-3"));

    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-3", focus: ["pane-3"] });
  });

  it("keeps nothing of a member on no loan: hidden with the maximize on another, or on the grid", async () => {
    const cases: [ProjectView, string][] = [
      [{ focus: ["pane-1"], minimized: ["pane-3"] }, "pane-3"],
      [{ focus: ["pane-1"] }, "pane-1"],
    ];
    for (const [view, pane] of cases) {
      const deck = stageDeck(deckWith(view));
      const before = deck.getSnapshot();

      await deck.write((steps) => keepOn(steps, "ws-1", pane));

      expect(deck.getSnapshot()).toBe(before);
    }
  });

  it.each(loans)(
    "goes back to the shelf for %s when the maximize ends, the selection on the first member on the grid",
    async (_, hidden) => {
      const deck = stageDeck(deckWith({ select: "pane-3", focus: ["pane-3"], ...hidden }));

      await deck.write((steps) => endMaximizeOn(steps, "ws-1", "team-1"));

      expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-1", ...hidden });
    },
  );

  it("goes back to the shelf when another takes the maximize — the selection off it", async () => {
    const deck = stageDeck(deckWith({ select: "pane-3", focus: ["pane-3"], minimized: ["pane-1", "pane-3"] }));

    await deck.write((steps) => flipSpotlightOn(steps, "ws-1", "pane-2"));

    // pane-2 alone on the grid now: its key is masked, and it is selected.
    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({
      teamOpen: "team-1",
      select: "pane-2",
      focus: ["pane-2"],
      minimized: ["pane-1", "pane-3"],
    });
  });

  it("leaves the selection where it was when the loan it ends did not hold it", async () => {
    const deck = stageDeck(deckWith({ select: "pane-2", focus: ["pane-3"], minimized: ["pane-3"] }));

    await deck.write((steps) => flipSpotlightOn(steps, "ws-1", "pane-3"));

    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-2", minimized: ["pane-3"] });
  });
});

describe("flipSpotlightOn", () => {
  it("maximizes a member, and gives the maximize back, the selection left as it is: no loan ends", async () => {
    const deck = stageDeck(deckWith({ select: "pane-2" }));

    await deck.write((steps) => flipSpotlightOn(steps, "ws-1", "pane-2"));
    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-2", focus: ["pane-2"] });

    await deck.write((steps) => flipSpotlightOn(steps, "ws-1", "pane-2"));
    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-2" });
  });
});

describe("settleLoneLoanOn — a loan its grid shows no maximize for", () => {
  /** pane-3 on loan, hidden by each reason alone and by both, alone on its
   * grid: pane-1 and pane-2 minimized. */
  const alone: [string, ProjectView][] = [
    ["minimized", { minimized: ["pane-1", "pane-2", "pane-3"] }],
    ["suspendedTray", { minimized: ["pane-1", "pane-2"], suspendedTray: ["pane-3"] }],
    ["both reasons", { minimized: ["pane-1", "pane-2", "pane-3"], suspendedTray: ["pane-3"] }],
  ];

  it.each(alone)("keeps a member on loan alone on its grid hidden by %s on the stage: every reason off, the masked key given back, the selection kept", async (_, hidden) => {
    const deck = stageDeck(deckWith({ select: "pane-3", focus: ["pane-3"], ...hidden }));

    await deck.write((steps) => settleLoneLoanOn(steps, "ws-1", "team-1"));

    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-3", minimized: ["pane-1", "pane-2"] });
  });

  it("keeps the member alone selected as the person saw it, though a minimize away left the deck no selection", async () => {
    const deck = stageDeck(deckWith({ focus: ["pane-3"], minimized: ["pane-1", "pane-2", "pane-3"] }));

    await deck.write((steps) => settleLoneLoanOn(steps, "ws-1", "team-1"));

    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-3", minimized: ["pane-1", "pane-2"] });
  });

  it("reads the loan off the deck the person saw: one alone then is kept though another stands beside it now", async () => {
    const deck = stageDeck(deckWith({ select: "pane-3", focus: ["pane-3"], minimized: ["pane-1", "pane-2", "pane-3"] }));
    const seen = deck.getSnapshot();
    deck.dispatch({ type: "toggleMinimize", projectId: "ws-1", paneId: "pane-2" });

    await deck.write((steps) => settleLoneLoanOn(steps, "ws-1", "team-1", seen));

    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-3", minimized: ["pane-1"] });
  });

  it.each<[string, ProjectView]>([
    ["a loan with another member after it, its maximize shown", { select: "pane-1", focus: ["pane-1"], minimized: ["pane-1", "pane-3"] }],
    ["a loan with another member before it, its maximize shown", { select: "pane-3", focus: ["pane-3"], minimized: ["pane-1", "pane-3"] }],
    ["a member alone with no reason, its own key masked", { select: "pane-3", focus: ["pane-3"], minimized: ["pane-1", "pane-2"] }],
    ["a grid nobody stands on", { minimized: ["pane-1", "pane-2", "pane-3"] }],
  ])("changes nothing of %s", async (_, view) => {
    const deck = stageDeck(deckWith(view));
    const before = deck.getSnapshot();

    await deck.write((steps) => settleLoneLoanOn(steps, "ws-1", "team-1"));

    expect(deck.getSnapshot()).toBe(before);
  });
});
