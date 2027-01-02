import { describe, expect, it } from "vitest";
import { hiddenBy, stagePanes, type HideReason, type ProjectView } from "../../domain/deck";
import { teamedProject } from "../../domain/deck/reducer.testSupport";
import { deckWith } from "../../presentation/deckSteps.test-support";
import { inFrontOn, revealOn, showOn } from "../../presentation/paneViewActions";
import { paneOnScreen } from "../../presentation/stage/onStage";
import { stageDeck, type StageDeck } from "../deckWrites.test-support";

/** Reveal `paneId` on `deck`. */
const reveal = (deck: StageDeck, paneId: string) => deck.write((steps) => revealOn(steps, "ws-1", paneId));

/** Show `paneId` on `deck`, as the person's show does. */
const show = (deck: StageDeck, paneId: string) => deck.write((steps) => showOn(steps, "ws-1", paneId));

// One view per reason a pane can be off the grid. The Record is the point:
// a reason added to the domain without a fixture here fails to compile,
// and the exhaustive switch a show and a reveal share fails to compile
// without an action.
const hiddenViews: Record<HideReason, ProjectView> = {
  minimized: { select: "pane-1", minimized: ["pane-2"] },
  suspendedTray: { select: "pane-1", suspendedTray: ["pane-2"] },
};
const hideReason = (key: string): key is HideReason => key in hiddenViews;

/** pane-2 off the grid by each reason alone, and by every one at once —
 * as a suspend from the grid leaves it. */
const offTheGrid: [string, ProjectView][] = [
  ...Object.keys(hiddenViews)
    .filter(hideReason)
    .map((reason): [string, ProjectView] => [reason, hiddenViews[reason]]),
  ["every reason", { select: "pane-1", minimized: ["pane-2"], suspendedTray: ["pane-2"] }],
];

describe("revealOn", () => {
  it("opens the pane's team before any marker comes off — a reveal into another team lands there", async () => {
    // A notification about a pane of a team that is not open: the click has
    // to end with that pane in front of the person, which means its team
    // open FIRST — the restore's own highlight has to land on the slice
    // that is then in view, and a marker removed on a closed team's pane
    // would reveal nothing.
    const deck = stageDeck(deckWith({ select: "pane-1", minimized: ["pane-2"] }, true));

    await reveal(deck, "pane-2");

    const after = deck.getSnapshot();
    expect(after.viewByProject["ws-1"]).toEqual({ teamOpen: "team-2", select: "pane-2" });
    expect(paneOnScreen(stagePanes(after.projects[0], after.viewByProject["ws-1"]), after.viewByProject["ws-1"], "pane-2")).toBe(true);
  });

  it("switches maximize spotlight to an addressed hidden pane, the selection with it", async () => {
    const deck = stageDeck(deckWith({ select: "pane-1", focus: ["pane-1"] }));

    await reveal(deck, "pane-2");

    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({
      teamOpen: "team-1",
      select: "pane-2",
      focus: ["pane-2"],
    });
  });

  it("keeps the maximize on an addressed pane that is the maximize", async () => {
    const deck = stageDeck(deckWith({ select: "pane-1", focus: ["pane-1"] }));

    await reveal(deck, "pane-1");

    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-1", focus: ["pane-1"] });
  });

  it("a reveal into another team neither takes nor drops the spotlight the open team left", async () => {
    // pane-1 is team-1's spotlight, which says nothing about team-2's grid:
    // pane-2 is revealed plain, and team-1 is still maximized to come back to.
    const deck = stageDeck(deckWith({ select: "pane-1", focus: ["pane-1"] }, true));

    await reveal(deck, "pane-2");

    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({
      teamOpen: "team-2",
      select: "pane-2",
      focus: ["pane-1"],
    });
  });

  it.each(Object.keys(hiddenViews).filter(hideReason))(
    "reveals a pane hidden by %s, and it is on screen afterwards",
    async (reason) => {
      const deck = stageDeck(deckWith(hiddenViews[reason]));

      await reveal(deck, "pane-2");

      const after = deck.getSnapshot();
      // The RAW marker is gone — checked on the list itself, not through the
      // reading, so a reading that stopped seeing this reason cannot pass
      // its own test.
      expect(after.viewByProject["ws-1"]?.[reason] ?? []).not.toContain("pane-2");
      expect(hiddenBy(after.viewByProject["ws-1"], "pane-2")).toEqual([]);
      expect(
        paneOnScreen(
          stagePanes(after.projects[0], after.viewByProject["ws-1"]),
          after.viewByProject["ws-1"],
          "pane-2",
        ),
      ).toBe(true);
    },
  );

  it("removes every placement marker from an addressed pane", async () => {
    const deck = stageDeck(deckWith({
      select: "pane-1",
      focus: ["pane-1"],
      minimized: ["pane-2"],
      suspendedTray: ["pane-2"],
    }));

    await reveal(deck, "pane-2");

    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({
      teamOpen: "team-1",
      select: "pane-2",
    });
  });

  it.each(offTheGrid)(
    "brings a pane hidden by %s under a maximize back to its place, the maximize dropped — unlike the person's show",
    async (_, hidden) => {
      // pane-1 maximized over pane-3, pane-2 off the grid: an agent's reveal
      // keeps today's way, the grid back.
      const deck = stageDeck(deckWith({ ...hidden, focus: ["pane-1"] }));

      await reveal(deck, "pane-2");

      expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-2" });
    },
  );
});

describe("showOn — the person's show, changing as little as possible", () => {
  it.each(offTheGrid)("brings a pane hidden by %s back to its place when no maximize is up", async (_, hidden) => {
    const deck = stageDeck(deckWith(hidden));

    await show(deck, "pane-2");

    const after = deck.getSnapshot();
    expect(after.viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-2" });
    expect(paneOnScreen(stagePanes(after.projects[0], after.viewByProject["ws-1"]), after.viewByProject["ws-1"], "pane-2")).toBe(true);
  });

  it.each(offTheGrid)("brings a pane hidden by %s into the maximize up on its grid, on loan to it: every reason kept", async (_, hidden) => {
    // pane-1 maximized over pane-3: the person's maximize stands, and the
    // pane shown comes into it rather than taking it down — keeping why it
    // was hidden, so it goes back to the shelf when the maximize ends. The
    // selection follows the maximize onto it: the one pane its grid shows.
    const deck = stageDeck(deckWith({ ...hidden, focus: ["pane-1"] }));

    await show(deck, "pane-2");

    const after = deck.getSnapshot();
    expect(after.viewByProject["ws-1"]).toEqual({ ...hidden, teamOpen: "team-1", select: "pane-2", focus: ["pane-2"] });
    expect(hiddenBy(after.viewByProject["ws-1"], "pane-2")).toEqual(hiddenBy(hidden, "pane-2"));
    expect(paneOnScreen(stagePanes(after.projects[0], after.viewByProject["ws-1"]), after.viewByProject["ws-1"], "pane-2")).toBe(true);
  });

  it.each(offTheGrid)("sends a pane hidden by %s, shown into the maximize, back to the shelf when the maximize ends", async (_, hidden) => {
    const deck = stageDeck(deckWith({ ...hidden, focus: ["pane-1"] }));
    await show(deck, "pane-2");

    deck.dispatch({ type: "toggleFocus", projectId: "ws-1", paneId: "pane-2" });

    const after = deck.getSnapshot();
    expect(after.viewByProject["ws-1"]).toEqual({ ...hidden, teamOpen: "team-1" });
    expect(paneOnScreen(stagePanes(after.projects[0], after.viewByProject["ws-1"]), after.viewByProject["ws-1"], "pane-2")).toBe(false);
  });

  it.each(offTheGrid)("leaves a pane hidden by %s on loan to the maximize as it is: no reason off, the maximize kept", async (_, hidden) => {
    // Shown and revealed alike: it is in front of the person already, and
    // selected — the maximize took the selection with it.
    for (const bring of [show, reveal]) {
      const deck = stageDeck(deckWith({ ...hidden, select: "pane-2", focus: ["pane-2"] }));
      const before = deck.getSnapshot();

      await bring(deck, "pane-2");

      expect(deck.getSnapshot()).toBe(before);
    }
  });

  it("hands the maximize over to a pane behind it, the selection with it", async () => {
    const deck = stageDeck(deckWith({ select: "pane-1", focus: ["pane-1"] }));

    await show(deck, "pane-2");

    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-2", focus: ["pane-2"] });
  });

  it("leaves the maximize as it is when the pane shown is the maximize", async () => {
    const deck = stageDeck(deckWith({ select: "pane-1", focus: ["pane-1"] }));

    await show(deck, "pane-1");

    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-1", focus: ["pane-1"] });
  });

  it("opens the pane's team first, and leaves the maximize of the team it left as it was", async () => {
    // pane-2 on team-2, which is not open, and minimized there; team-1
    // maximized on pane-1, which says nothing of team-2's grid.
    const deck = stageDeck(deckWith({ select: "pane-1", focus: ["pane-1"], minimized: ["pane-2"] }, true));

    await show(deck, "pane-2");

    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-2", select: "pane-2", focus: ["pane-1"] });
  });

  it("reads the maximize as the stage shows it: one left on the grid shows none, so the pane comes back beside it", async () => {
    // focus names pane-1, but pane-2 and pane-3 are off the grid: pane-1
    // stands alone, and the stage shows it as a grid of one, not maximized.
    const deck = stageDeck(deckWith({ select: "pane-1", focus: ["pane-1"], minimized: ["pane-2", "pane-3"] }));

    await show(deck, "pane-2");

    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-2", minimized: ["pane-3"] });
  });

  it("shows nothing of a pane the deck does not hold", async () => {
    const deck = stageDeck(deckWith({ select: "pane-1", minimized: ["pane-2"] }, true));
    const before = deck.getSnapshot();

    await show(deck, "pane-9");

    expect(deck.getSnapshot()).toBe(before);
  });
});

describe("a show or a reveal beside a member on loan to the maximize, alone on its grid", () => {
  it("keeps the member on the stage and brings the pane beside it, selected, in no maximize — shown and revealed alike", async () => {
    for (const bring of [showOn, revealOn]) {
      // pane-1 minimized and on loan, pane-2 and pane-3 minimized: pane-1
      // stands alone, its maximize masked — a plain tile to the person.
      const deck = stageDeck(deckWith({ select: "pane-1", focus: ["pane-1"], minimized: ["pane-1", "pane-2", "pane-3"] }));

      await deck.write((steps) => inFrontOn(steps, "ws-1", "pane-2", bring));

      const after = deck.getSnapshot();
      const view = after.viewByProject["ws-1"];
      expect(view, bring.name).toEqual({ teamOpen: "team-1", select: "pane-2", minimized: ["pane-3"] });
      const panes = stagePanes(after.projects[0], view);
      for (const pane of ["pane-1", "pane-2"]) expect(paneOnScreen(panes, view, pane), `${bring.name} ${pane}`).toBe(true);
    }
  });
});

describe("inFrontOn — a pane brought in front of the person", () => {
  it("puts the project on screen and selects the pane even where its show selects nothing — a pane on its grid already", async () => {
    // ws-2 on screen in front of ws-1, whose pane-3 stands on the open grid
    // unselected: the show takes nothing off it.
    const deck = stageDeck(deckWith({ select: "pane-1" }));
    deck.dispatch({ type: "createProject", project: teamedProject("ws-2", ["pane-9"], "team-9"), at: "2026-01-01T00:00:00.000Z" });
    expect(deck.getSnapshot().activeId).toBe("ws-2");

    await deck.write((steps) => inFrontOn(steps, "ws-1", "pane-3", showOn));

    expect(deck.getSnapshot().activeId).toBe("ws-1");
    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-3" });
  });
});
