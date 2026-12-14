import { describe, expect, it } from "vitest";
import type { WorkspaceView } from "../../domain/deck";
import type { Outcome } from "../../ipc/generated/arrangement/Outcome";
import { deckWith, stepsOn } from "../deckSteps.test-support";
import { afterShapeOn } from "./afterShape";

type Shaped = Exclude<Outcome, { kind: "refused" }>;

/** pane-1, the lead, around whom lead + others stands. */
const leadOthers: Shaped = { kind: "applied", step: { kind: "leadOthers", lead: "pane-1" } };

/** Every outcome that brings no one back onto the grid — lead + others
 * around a lead already on it included. */
const nobodyBack: [string, Shaped][] = [
  ["the even grid applied", { kind: "applied", step: { kind: "evenGrid" } }],
  ["lead + others applied around a lead on the grid", leadOthers],
  ["a minimize applied", { kind: "applied", step: { kind: "minimized", panes: ["pane-2"] } }],
  ["unchanged", { kind: "unchanged" }],
  ["undone, no one to unhide", { kind: "undone", unhide: [] }],
];

/** pane-1 off the grid by each reason alone, and by both at once. */
const leadHidden: [string, WorkspaceView][] = [
  ["minimized", { minimized: ["pane-1"] }],
  ["suspendedTray", { suspendedTray: ["pane-1"] }],
  ["both reasons", { minimized: ["pane-1"], suspendedTray: ["pane-1"] }],
];

describe("afterShapeOn", () => {
  it("opens the team when its card asked — before its lead comes back, so the selection lands as the team then stands", () => {
    // The cards level: team-1 (pane-1, the lead, and pane-3) and team-2;
    // team-1's lead minimized.
    const deck = deckWith({ teamOpen: undefined, minimized: ["pane-1"] }, true);

    afterShapeOn(stepsOn(deck), "ws-1", "team-1", leadOthers, "card");

    // The opening put the highlight on the member then on the grid; the
    // lead came back after, without the keyboard.
    expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-3" });
  });

  it.each(["crumb", "plaque"] as const)("opens nothing when the %s asked", (asker) => {
    const deck = deckWith({ teamOpen: "team-2", select: "pane-2" }, true);
    const before = deck.getSnapshot();

    afterShapeOn(stepsOn(deck), "ws-1", "team-1", { kind: "unchanged" }, asker);

    expect(deck.getSnapshot()).toBe(before);
  });

  it("opens nothing when its card asked but the person has opened a team since — the one they look at stays", () => {
    const deck = deckWith({ teamOpen: "team-2", select: "pane-2" }, true);
    const before = deck.getSnapshot();

    afterShapeOn(stepsOn(deck), "ws-1", "team-1", { kind: "unchanged" }, "card");

    expect(deck.getSnapshot()).toBe(before);
  });

  it("ends the maximize a team was left with once its card opened it", () => {
    // Every team keeps its own spotlight: team-1's comes back as it opens.
    const deck = deckWith({ teamOpen: undefined, focus: ["pane-1"] }, true);

    afterShapeOn(stepsOn(deck), "ws-1", "team-1", { kind: "applied", step: { kind: "evenGrid" } }, "card");

    expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-1" });
  });

  it("ends the maximize of the plaque's team without opening it", () => {
    const deck = deckWith({ teamOpen: "team-2", select: "pane-2", focus: ["pane-1"] }, true);

    afterShapeOn(stepsOn(deck), "ws-1", "team-1", { kind: "undone", unhide: [] }, "plaque");

    expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({ teamOpen: "team-2", select: "pane-2" });
  });

  it.each(leadHidden)(
    "shows a lead hidden by %s that lead + others stands around, without the keyboard, and ends the maximize",
    (_, hidden) => {
      const deck = deckWith({ select: "pane-2", focus: ["pane-2"], ...hidden });

      afterShapeOn(stepsOn(deck), "ws-1", "team-1", leadOthers, "crumb");

      expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-2" });
    },
  );

  it("shows every member Undo unhides, without the keyboard", () => {
    const deck = deckWith({ select: "pane-1", minimized: ["pane-2"], suspendedTray: ["pane-3"] });

    afterShapeOn(stepsOn(deck), "ws-1", "team-1", { kind: "undone", unhide: ["pane-2", "pane-3"] }, "crumb");

    expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-1" });
  });

  it.each(nobodyBack)("ends the team's maximize after %s, so the shape is seen", (_, outcome) => {
    const deck = deckWith({ select: "pane-1", focus: ["pane-1"] });

    afterShapeOn(stepsOn(deck), "ws-1", "team-1", outcome, "crumb");

    expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-1" });
  });

  it.each(nobodyBack)("writes nothing after %s when no maximize is up", (_, outcome) => {
    const deck = deckWith({ select: "pane-2" });
    const before = deck.getSnapshot();

    afterShapeOn(stepsOn(deck), "ws-1", "team-1", outcome, "crumb");

    expect(deck.getSnapshot()).toBe(before);
  });
});

describe("afterShapeOn with a member on loan to the maximize", () => {
  it("ends the loan with the maximize: the member back on the shelf, the selection off it", () => {
    // pane-3 minimized, on loan to team-1's maximize, and selected.
    const deck = deckWith({ select: "pane-3", focus: ["pane-3"], minimized: ["pane-3"] });

    afterShapeOn(stepsOn(deck), "ws-1", "team-1", { kind: "applied", step: { kind: "evenGrid" } }, "crumb");

    expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-1", minimized: ["pane-3"] });
  });

  it("brings back the lead lead + others stands around though it was on loan, and ends the maximize", () => {
    const deck = deckWith({ select: "pane-1", focus: ["pane-1"], minimized: ["pane-1"] });

    afterShapeOn(stepsOn(deck), "ws-1", "team-1", leadOthers, "crumb");

    expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-1" });
  });
});

describe("afterShapeOn beside a member on loan to the maximize, alone on its grid", () => {
  /** pane-3 minimized, on loan to team-1's maximize and selected, standing
   * alone — pane-1 and pane-2 minimized: its maximize masked, a plain tile
   * to the person. */
  const lone = () => deckWith({ select: "pane-3", focus: ["pane-3"], minimized: ["pane-1", "pane-2", "pane-3"] });

  it.each<[string, Shaped, string]>([
    ["lead + others stands its lead", leadOthers, "pane-2"],
    ["Undo unhides a member", { kind: "undone", unhide: ["pane-2"] }, "pane-1"],
  ])("keeps it on the stage when %s beside it — no maximize the person never saw springs up only to send it to the shelf", (_, outcome, still) => {
    const deck = lone();

    afterShapeOn(stepsOn(deck), "ws-1", "team-1", outcome, "crumb");

    expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-3", minimized: [still] });
  });
});
