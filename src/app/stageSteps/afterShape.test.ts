import { describe, expect, it } from "vitest";
import type { ProjectView } from "../../domain/deck";
import type { Intent } from "../../ipc/generated/arrangement/Intent";
import type { Outcome } from "../../ipc/generated/arrangement/Outcome";
import { deckWith } from "../../presentation/deckSteps.test-support";
import { stageDeck } from "../deckWrites.test-support";
import { afterShapeOn } from "../../presentation/stage/afterShape";

type Shaped = Exclude<Outcome, { kind: "refused" }>;

/** pane-1, the lead, around whom lead + others stands. */
const leadOthers: Shaped = { kind: "applied", step: { kind: "leadOthers", lead: "pane-1" } };

/** Every outcome that brings no one back onto the grid and minimizes no
 * one — lead + others around a lead already on it included. */
const nobodyBack: [string, Shaped][] = [
  ["the even grid applied", { kind: "applied", step: { kind: "evenGrid" } }],
  ["lead + others applied around a lead on the grid", leadOthers],
  ["a resize applied", { kind: "applied", step: { kind: "resized" } }],
  ["unchanged", { kind: "unchanged" }],
  ["undone, no one to unhide", { kind: "undone", unhide: [] }],
];

/** The side of a divider a release took past its minimum: `panes`. */
const minimized = (...panes: string[]): Shaped => ({ kind: "visibility", attempt: 1, change: "hide", panes });

/** pane-1 off the grid by each reason alone, and by both at once. */
const leadHidden: [string, ProjectView][] = [
  ["minimized", { minimized: ["pane-1"] }],
  ["suspendedTray", { suspendedTray: ["pane-1"] }],
  ["both reasons", { minimized: ["pane-1"], suspendedTray: ["pane-1"] }],
];

describe("afterShapeOn", () => {
  it.each([leadOthers, { kind: "unchanged", lead: "pane-1" }] as const)(
    "opens the team and shows its minimized lead when Focus is $kind from the card",
    async (outcome) => {
      // The cards level: team-1 (pane-1, the lead, and pane-3) and team-2;
      // team-1's lead minimized.
      const deck = stageDeck(deckWith({ teamOpen: undefined, minimized: ["pane-1"] }, true));

      await deck.write((steps) => afterShapeOn(steps, "ws-1", "team-1", outcome, "card"));

      // The opening put the highlight on the member then on the grid; the
      // lead came back after, without the keyboard.
      expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-3" });
    },
  );

  it.each(["crumb", "divider", "plaque"] as const)("opens nothing when the %s asked", async (asker) => {
    const deck = stageDeck(deckWith({ teamOpen: "team-2", select: "pane-2" }, true));
    const before = deck.getSnapshot();

    await deck.write((steps) => afterShapeOn(steps, "ws-1", "team-1", { kind: "unchanged" }, asker));

    expect(deck.getSnapshot()).toBe(before);
  });

  it.each(["crumb", "divider", "plaque"] as const)("opens nothing from the cards level when the %s asked — only a card opens its team", async (asker) => {
    const deck = stageDeck(deckWith({ teamOpen: undefined }, true));
    const before = deck.getSnapshot();

    await deck.write((steps) => afterShapeOn(steps, "ws-1", "team-1", { kind: "unchanged" }, asker));

    expect(deck.getSnapshot()).toBe(before);
  });

  it("opens nothing when its card asked but the person has opened a team since — the one they look at stays", async () => {
    const deck = stageDeck(deckWith({ teamOpen: "team-2", select: "pane-2" }, true));
    const before = deck.getSnapshot();

    await deck.write((steps) => afterShapeOn(steps, "ws-1", "team-1", { kind: "unchanged" }, "card"));

    expect(deck.getSnapshot()).toBe(before);
  });

  it("opens nothing when its card asked but the person started a rename on the cards since — the rest of the view is written", async () => {
    const deck = stageDeck(deckWith({ teamOpen: undefined, minimized: ["pane-1"] }, true));

    await deck.write((steps) => afterShapeOn(steps, "ws-1", "team-1", leadOthers, "card", true));

    const view = deck.getSnapshot().viewByProject["ws-1"];
    expect(view?.teamOpen).toBeUndefined();
    // The lead the outcome stands around came back all the same.
    expect(view?.minimized ?? []).toEqual([]);
  });

  it("ends the maximize a team was left with once its card opened it", async () => {
    // Every team keeps its own spotlight: team-1's comes back as it opens.
    const deck = stageDeck(deckWith({ teamOpen: undefined, focus: ["pane-1"] }, true));

    await deck.write((steps) => afterShapeOn(steps, "ws-1", "team-1", { kind: "applied", step: { kind: "evenGrid" } }, "card"));

    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-1" });
  });

  it("ends the maximize of the plaque's team without opening it", async () => {
    const deck = stageDeck(deckWith({ teamOpen: "team-2", select: "pane-2", focus: ["pane-1"] }, true));

    await deck.write((steps) => afterShapeOn(steps, "ws-1", "team-1", { kind: "undone", unhide: [] }, "plaque"));

    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-2", select: "pane-2" });
  });

  it.each(leadHidden)(
    "shows a lead hidden by %s that lead + others stands around, without the keyboard, and ends the maximize",
    async (_, hidden) => {
      const deck = stageDeck(deckWith({ select: "pane-2", focus: ["pane-2"], ...hidden }));

      await deck.write((steps) => afterShapeOn(steps, "ws-1", "team-1", leadOthers, "crumb"));

      expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-2" });
    },
  );

  it("shows every member Undo unhides, without the keyboard", async () => {
    const deck = stageDeck(deckWith({ select: "pane-1", minimized: ["pane-2"], suspendedTray: ["pane-3"] }));

    await deck.write((steps) => afterShapeOn(steps, "ws-1", "team-1", { kind: "visibility", attempt: 1, change: "show", panes: ["pane-2", "pane-3"] }, "crumb"));

    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-1" });
  });

  it.each(nobodyBack)("ends the team's maximize after %s, so the shape is seen", async (_, outcome) => {
    const deck = stageDeck(deckWith({ select: "pane-1", focus: ["pane-1"] }));

    await deck.write((steps) => afterShapeOn(steps, "ws-1", "team-1", outcome, "crumb"));

    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-1" });
  });

  it.each(nobodyBack)("writes nothing after %s when no maximize is up", async (_, outcome) => {
    const deck = stageDeck(deckWith({ select: "pane-2" }));
    const before = deck.getSnapshot();

    await deck.write((steps) => afterShapeOn(steps, "ws-1", "team-1", outcome, "crumb"));

    expect(deck.getSnapshot()).toBe(before);
  });
});

describe("afterShapeOn after a divider's release past the minimum", () => {
  it("minimizes each member of the side the machine answered, the selection on the first member left on the grid", async () => {
    const deck = stageDeck(deckWith({ select: "pane-1" }));

    await deck.write((steps) => afterShapeOn(steps, "ws-1", "team-1", minimized("pane-1", "pane-2"), "divider"));

    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-3", minimized: ["pane-1", "pane-2"] });
  });

  it("leaves the selection where it is when the member minimized was not selected", async () => {
    const deck = stageDeck(deckWith({ select: "pane-1" }));

    await deck.write((steps) => afterShapeOn(steps, "ws-1", "team-1", minimized("pane-3"), "divider"));

    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-1", minimized: ["pane-3"] });
  });

  it("keeps the last member on its grid by the one rule a minimize goes by — no other check", async () => {
    // Every member answered: the grid keeps the last of them, as View ▸
    // Minimize Agent would.
    const deck = stageDeck(deckWith({ select: "pane-2" }));

    await deck.write((steps) => afterShapeOn(steps, "ws-1", "team-1", minimized("pane-1", "pane-2", "pane-3"), "divider"));

    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-3", minimized: ["pane-1", "pane-2"] });
  });

  it("reports only members newly minimized by the write", async () => {
    const deck = stageDeck(deckWith({ select: "pane-1", minimized: ["pane-2"] }));
    const command = minimized("pane-2", "pane-9", "pane-3", "pane-1");
    const hidden = await deck.write((steps) => afterShapeOn(steps, "ws-1", "team-1", command, "divider"));
    expect(hidden).toEqual(["pane-3"]);
    expect(deck.getSnapshot().viewByProject["ws-1"]?.minimized).toEqual(["pane-2", "pane-3"]);
  });

  it.each(nobodyBack)("minimizes no one after %s", async (_, outcome) => {
    const deck = stageDeck(deckWith({ select: "pane-1" }));
    const before = deck.getSnapshot();

    await deck.write((steps) => afterShapeOn(steps, "ws-1", "team-1", outcome, "divider"));

    expect(deck.getSnapshot()).toBe(before);
  });
});

describe("afterShapeOn with a member on loan to the maximize", () => {
  it("ends the loan with the maximize: the member back on the shelf, the selection off it", async () => {
    // pane-3 minimized, on loan to team-1's maximize, and selected.
    const deck = stageDeck(deckWith({ select: "pane-3", focus: ["pane-3"], minimized: ["pane-3"] }));

    await deck.write((steps) => afterShapeOn(steps, "ws-1", "team-1", { kind: "applied", step: { kind: "evenGrid" } }, "crumb"));

    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-1", minimized: ["pane-3"] });
  });

  it.each<[string, Shaped, Intent | undefined, string]>([
    ["Focus applies", leadOthers, undefined, "pane-1"],
    ["Focus is unchanged and names a different lead", { kind: "unchanged", lead: "pane-1" }, { kind: "leadOthers", selected: "pane-2" }, "pane-2"],
    ["an older host answers Focus without a lead", { kind: "unchanged" }, { kind: "leadOthers", selected: "pane-1" }, "pane-1"],
  ])("keeps the lead on the grid and ends the maximize when %s", async (_, outcome, intent, loan) => {
    const deck = stageDeck(deckWith({ select: loan, focus: [loan], minimized: ["pane-1", "pane-2"] }));

    await deck.write((steps) => afterShapeOn(steps, "ws-1", "team-1", outcome, "crumb", false, true, intent));

    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-1", minimized: ["pane-2"] });
  });
});

describe("afterShapeOn beside a member on loan to the maximize, alone on its grid", () => {
  /** pane-3 minimized, on loan to team-1's maximize and selected, standing
   * alone — pane-1 and pane-2 minimized: its maximize masked, a plain tile
   * to the person. */
  const lone = () => stageDeck(deckWith({ select: "pane-3", focus: ["pane-3"], minimized: ["pane-1", "pane-2", "pane-3"] }));

  it.each<[string, Shaped, string]>([
    ["lead + others stands its lead", leadOthers, "pane-2"],
    ["Undo unhides a member", { kind: "visibility", attempt: 1, change: "show", panes: ["pane-2"] }, "pane-1"],
  ])("keeps it on the stage when %s beside it — no maximize the person never saw springs up only to send it to the shelf", async (_, outcome, still) => {
    const deck = lone();

    await deck.write((steps) => afterShapeOn(steps, "ws-1", "team-1", outcome, "crumb"));

    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-3", minimized: [still] });
  });
});

describe("afterShapeOn after a tile moved by its header", () => {
  it.each([
    ["moved beside another", { kind: "moved", pane: "pane-3" }],
    ["swapped with another", { kind: "swapped", pane: "pane-3" }],
  ] as const)("gives the keyboard to the tile %s", async (_, step) => {
    const deck = stageDeck(deckWith({ select: "pane-1" }));

    await deck.write((steps) => afterShapeOn(steps, "ws-1", "team-1", { kind: "applied", step }, "divider"));

    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-3" });
  });

  it.each([
    ["unchanged", { kind: "unchanged" }],
    ["undone", { kind: "undone", unhide: [] }],
  ] as [string, Shaped][])("leaves the keyboard where it is when the move came back %s", async (_, outcome) => {
    const deck = stageDeck(deckWith({ select: "pane-1" }));
    const before = deck.getSnapshot();

    await deck.write((steps) => afterShapeOn(steps, "ws-1", "team-1", outcome, "divider"));

    expect(deck.getSnapshot()).toBe(before);
  });
});
