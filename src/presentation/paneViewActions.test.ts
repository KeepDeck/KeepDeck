import { describe, expect, it, vi } from "vitest";
import { hiddenBy, stagePanes, type HideReason, type WorkspaceView } from "../domain/deck";
import { teamedWorkspace } from "../domain/deck/reducer.testSupport";
import { deckWith, stepsOn, type ReducedDeck } from "./deckSteps.test-support";
import { createPaneActivation, createPaneViewActions, inFrontOn, revealOn, showOn, type StageStep } from "./paneViewActions";
import type { ShapeAsk, ShapeResult } from "./stage/afterShape";
import { paneOnScreen } from "./stage/onStage";

/** Reveal `paneId` on `deck`. */
const reveal = (deck: ReducedDeck, paneId: string) => revealOn(stepsOn(deck), "ws-1", paneId);

/** Show `paneId` on `deck`, as the person's show does. */
const show = (deck: ReducedDeck, paneId: string) => showOn(stepsOn(deck), "ws-1", paneId);

// One view per reason a pane can be off the grid. The Record is the point:
// a reason added to the domain without a fixture here fails to compile,
// and the exhaustive switch a show and a reveal share fails to compile
// without an action.
const hiddenViews: Record<HideReason, WorkspaceView> = {
  minimized: { select: "pane-1", minimized: ["pane-2"] },
  suspendedTray: { select: "pane-1", suspendedTray: ["pane-2"] },
};
const hideReason = (key: string): key is HideReason => key in hiddenViews;

/** pane-2 off the grid by each reason alone, and by every one at once —
 * as a suspend from the grid leaves it. */
const offTheGrid: [string, WorkspaceView][] = [
  ...Object.keys(hiddenViews)
    .filter(hideReason)
    .map((reason): [string, WorkspaceView] => [reason, hiddenViews[reason]]),
  ["every reason", { select: "pane-1", minimized: ["pane-2"], suspendedTray: ["pane-2"] }],
];

/** The stage's maximize: written on `deck` and done — or, `failing`, not
 * written and failed. */
const stageOn = (deck: ReducedDeck, failing = false) => ({
  flipMaximized: async (wsId: string, paneId: string): Promise<StageStep> => {
    if (failing) return { kind: "failed" };
    deck.dispatch({ type: "toggleFocus", wsId, paneId });
    return { kind: "done" };
  },
  /** Keep on the stage, written on `deck` as the stage's keep writes it. */
  keep: async (wsId: string, paneId: string): Promise<StageStep> => {
    if (failing) return { kind: "failed" };
    deck.dispatch({ type: "toggleMinimize", wsId, paneId });
    return { kind: "done" };
  },
  /** A shape asked, and the view after it written as a card's item writes
   * it — the team opened, and its selection with it — or the stage's
   * answer `failing`. */
  shape: async (wsId: string, teamId: string, ask: ShapeAsk): Promise<ShapeResult> => {
    if (failing) return { kind: "failed", fault: { kind: "unreachable" }, outcome: { kind: "unchanged" } };
    if (ask.asker === "card") deck.dispatch({ type: "openTeam", wsId, teamId });
    return { kind: "done", outcome: { kind: "applied", step: { kind: "evenGrid" } } };
  },
});
const EVEN_FROM_CRUMB: ShapeAsk = { intent: { kind: "evenGrid" }, asker: "crumb" };

describe("revealOn", () => {
  it("opens the pane's team before any marker comes off — a reveal into another team lands there", () => {
    // A notification about a pane of a team that is not open: the click has
    // to end with that pane in front of the person, which means its team
    // open FIRST — the restore's own highlight has to land on the slice
    // that is then in view, and a marker removed on a closed team's pane
    // would reveal nothing.
    const deck = deckWith({ select: "pane-1", minimized: ["pane-2"] }, true);

    reveal(deck, "pane-2");

    const after = deck.getSnapshot();
    expect(after.viewByWs["ws-1"]).toEqual({ teamOpen: "team-2", select: "pane-2" });
    expect(paneOnScreen(stagePanes(after.workspaces[0], after.viewByWs["ws-1"]), after.viewByWs["ws-1"], "pane-2")).toBe(true);
  });

  it("switches maximize spotlight to an addressed hidden pane", () => {
    const deck = deckWith({ select: "pane-1", focus: ["pane-1"] });

    reveal(deck, "pane-2");

    expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({
      teamOpen: "team-1",
      select: "pane-1",
      focus: ["pane-2"],
    });
  });

  it("keeps the maximize on an addressed pane that is the maximize", () => {
    const deck = deckWith({ select: "pane-1", focus: ["pane-1"] });

    reveal(deck, "pane-1");

    expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-1", focus: ["pane-1"] });
  });

  it("a reveal into another team neither takes nor drops the spotlight the open team left", () => {
    // pane-1 is team-1's spotlight, which says nothing about team-2's grid:
    // pane-2 is revealed plain, and team-1 is still maximized to come back to.
    const deck = deckWith({ select: "pane-1", focus: ["pane-1"] }, true);

    reveal(deck, "pane-2");

    expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({
      teamOpen: "team-2",
      select: "pane-2",
      focus: ["pane-1"],
    });
  });

  it.each(Object.keys(hiddenViews).filter(hideReason))(
    "reveals a pane hidden by %s, and it is on screen afterwards",
    (reason) => {
      const deck = deckWith(hiddenViews[reason]);

      reveal(deck, "pane-2");

      const after = deck.getSnapshot();
      // The RAW marker is gone — checked on the list itself, not through the
      // reading, so a reading that stopped seeing this reason cannot pass
      // its own test.
      expect(after.viewByWs["ws-1"]?.[reason] ?? []).not.toContain("pane-2");
      expect(hiddenBy(after.viewByWs["ws-1"], "pane-2")).toEqual([]);
      expect(
        paneOnScreen(
          stagePanes(after.workspaces[0], after.viewByWs["ws-1"]),
          after.viewByWs["ws-1"],
          "pane-2",
        ),
      ).toBe(true);
    },
  );

  it("removes every placement marker from an addressed pane", () => {
    const deck = deckWith({
      select: "pane-1",
      focus: ["pane-1"],
      minimized: ["pane-2"],
      suspendedTray: ["pane-2"],
    });

    reveal(deck, "pane-2");

    expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({
      teamOpen: "team-1",
      select: "pane-2",
    });
  });

  it.each(offTheGrid)(
    "brings a pane hidden by %s under a maximize back to its place, the maximize dropped — unlike the person's show",
    (_, hidden) => {
      // pane-1 maximized over pane-3, pane-2 off the grid: an agent's reveal
      // keeps today's way, the grid back.
      const deck = deckWith({ ...hidden, focus: ["pane-1"] });

      reveal(deck, "pane-2");

      expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-2" });
    },
  );
});

describe("showOn — the person's show, changing as little as possible", () => {
  it.each(offTheGrid)("brings a pane hidden by %s back to its place when no maximize is up", (_, hidden) => {
    const deck = deckWith(hidden);

    show(deck, "pane-2");

    const after = deck.getSnapshot();
    expect(after.viewByWs["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-2" });
    expect(paneOnScreen(stagePanes(after.workspaces[0], after.viewByWs["ws-1"]), after.viewByWs["ws-1"], "pane-2")).toBe(true);
  });

  it.each(offTheGrid)("brings a pane hidden by %s into the maximize up on its grid, on loan to it: every reason kept", (_, hidden) => {
    // pane-1 maximized over pane-3: the person's maximize stands, and the
    // pane shown comes into it rather than taking it down — keeping why it
    // was hidden, so it goes back to the shelf when the maximize ends. The
    // selection is the bringing's (`inFrontOn`), not the show's.
    const deck = deckWith({ ...hidden, focus: ["pane-1"] });

    show(deck, "pane-2");

    const after = deck.getSnapshot();
    expect(after.viewByWs["ws-1"]).toEqual({ ...hidden, teamOpen: "team-1", focus: ["pane-2"] });
    expect(hiddenBy(after.viewByWs["ws-1"], "pane-2")).toEqual(hiddenBy(hidden, "pane-2"));
    expect(paneOnScreen(stagePanes(after.workspaces[0], after.viewByWs["ws-1"]), after.viewByWs["ws-1"], "pane-2")).toBe(true);
  });

  it.each(offTheGrid)("sends a pane hidden by %s, shown into the maximize, back to the shelf when the maximize ends", (_, hidden) => {
    const deck = deckWith({ ...hidden, focus: ["pane-1"] });
    show(deck, "pane-2");

    deck.dispatch({ type: "toggleFocus", wsId: "ws-1", paneId: "pane-2" });

    const after = deck.getSnapshot();
    expect(after.viewByWs["ws-1"]).toEqual({ ...hidden, teamOpen: "team-1" });
    expect(paneOnScreen(stagePanes(after.workspaces[0], after.viewByWs["ws-1"]), after.viewByWs["ws-1"], "pane-2")).toBe(false);
  });

  it.each(offTheGrid)("leaves a pane hidden by %s on loan to the maximize as it is: no reason off, the maximize kept", (_, hidden) => {
    // Shown and revealed alike: it is in front of the person already, and
    // the selection is the bringing's.
    for (const bring of [show, reveal]) {
      const deck = deckWith({ ...hidden, select: "pane-1", focus: ["pane-2"] });
      const before = deck.getSnapshot();

      bring(deck, "pane-2");

      expect(deck.getSnapshot()).toBe(before);
    }
  });

  it("hands the maximize over to a pane behind it", () => {
    const deck = deckWith({ select: "pane-1", focus: ["pane-1"] });

    show(deck, "pane-2");

    expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-1", focus: ["pane-2"] });
  });

  it("leaves the maximize as it is when the pane shown is the maximize", () => {
    const deck = deckWith({ select: "pane-1", focus: ["pane-1"] });

    show(deck, "pane-1");

    expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-1", focus: ["pane-1"] });
  });

  it("opens the pane's team first, and leaves the maximize of the team it left as it was", () => {
    // pane-2 on team-2, which is not open, and minimized there; team-1
    // maximized on pane-1, which says nothing of team-2's grid.
    const deck = deckWith({ select: "pane-1", focus: ["pane-1"], minimized: ["pane-2"] }, true);

    show(deck, "pane-2");

    expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({ teamOpen: "team-2", select: "pane-2", focus: ["pane-1"] });
  });

  it("reads the maximize as the stage shows it: one left on the grid shows none, so the pane comes back beside it", () => {
    // focus names pane-1, but pane-2 and pane-3 are off the grid: pane-1
    // stands alone, and the stage shows it as a grid of one, not maximized.
    const deck = deckWith({ select: "pane-1", focus: ["pane-1"], minimized: ["pane-2", "pane-3"] });

    show(deck, "pane-2");

    expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-2", minimized: ["pane-3"] });
  });

  it("shows nothing of a pane the deck does not hold", () => {
    const deck = deckWith({ select: "pane-1", minimized: ["pane-2"] }, true);
    const before = deck.getSnapshot();

    show(deck, "pane-9");

    expect(deck.getSnapshot()).toBe(before);
  });
});

describe("a show or a reveal beside a member on loan to the maximize, alone on its grid", () => {
  it("keeps the member on the stage and brings the pane beside it, selected, in no maximize — shown and revealed alike", () => {
    for (const bring of [showOn, revealOn]) {
      // pane-1 minimized and on loan, pane-2 and pane-3 minimized: pane-1
      // stands alone, its maximize masked — a plain tile to the person.
      const deck = deckWith({ select: "pane-1", focus: ["pane-1"], minimized: ["pane-1", "pane-2", "pane-3"] });

      inFrontOn(stepsOn(deck), "ws-1", "pane-2", bring);

      const after = deck.getSnapshot();
      const view = after.viewByWs["ws-1"];
      expect(view, bring.name).toEqual({ teamOpen: "team-1", select: "pane-2", minimized: ["pane-3"] });
      const panes = stagePanes(after.workspaces[0], view);
      for (const pane of ["pane-1", "pane-2"]) expect(paneOnScreen(panes, view, pane), `${bring.name} ${pane}`).toBe(true);
    }
  });
});

describe("PaneViewActions", () => {
  it("requests terminal focus after every maximize transition", async () => {
    const deck = deckWith({ select: "pane-1" });
    const observedLayouts: Array<readonly string[] | undefined> = [];
    const requestFocus = vi.fn(() =>
      observedLayouts.push(deck.getSnapshot().viewByWs["ws-1"]?.focus),
    );
    const actions = createPaneViewActions(stageOn(deck), { requestFocus }, deck);

    await actions.toggleMaximize("ws-1", "pane-1");
    await actions.toggleMaximize("ws-1", "pane-1");

    expect(requestFocus).toHaveBeenCalledTimes(2);
    expect(requestFocus).toHaveBeenLastCalledWith("pane-1");
    expect(observedLayouts).toEqual([["pane-1"], undefined]);
  });

  it("requests no focus for a maximize the stage did not write", async () => {
    const deck = deckWith({ select: "pane-1" });
    const requestFocus = vi.fn();
    const actions = createPaneViewActions(stageOn(deck, true), { requestFocus }, deck);

    await actions.toggleMaximize("ws-1", "pane-1");

    expect(deck.getSnapshot().viewByWs["ws-1"]?.focus).toBeUndefined();
    expect(requestFocus).not.toHaveBeenCalled();
  });
});

describe("PaneViewActions.keep — Keep on the stage from a header", () => {
  it("gives the keyboard back to the pane once its reason is off — its button took it", async () => {
    // pane-2 minimized, on loan to the maximize.
    const deck = deckWith({ select: "pane-2", focus: ["pane-2"], minimized: ["pane-2"] });
    const minimizedAtFocus: Array<readonly string[] | undefined> = [];
    const requestFocus = vi.fn(() => minimizedAtFocus.push(deck.getSnapshot().viewByWs["ws-1"]?.minimized));
    const actions = createPaneViewActions(stageOn(deck), { requestFocus }, deck);

    await actions.keep("ws-1", "pane-2");

    expect(requestFocus).toHaveBeenCalledExactlyOnceWith("pane-2");
    expect(minimizedAtFocus).toEqual([undefined]);
  });

  it("asks no keyboard for a keep the stage did not write", async () => {
    const deck = deckWith({ select: "pane-2", focus: ["pane-2"], minimized: ["pane-2"] });
    const requestFocus = vi.fn();
    const actions = createPaneViewActions(stageOn(deck, true), { requestFocus }, deck);

    await actions.keep("ws-1", "pane-2");

    expect(requestFocus).not.toHaveBeenCalled();
  });
});

describe("PaneViewActions.shapeTeam — an item of a team's shape from a ⋯", () => {
  it("gives the keyboard back to the pane selected as the item is chosen — the ⋯ took it — and asks nothing once the answer comes, by when the person may be typing elsewhere", async () => {
    const deck = deckWith({ select: "pane-2" });
    const requestFocus = vi.fn();
    let answer: (result: ShapeResult) => void = () => {};
    const stage = { ...stageOn(deck), shape: () => new Promise<ShapeResult>((resolve) => (answer = resolve)) };
    const actions = createPaneViewActions(stage, { requestFocus }, deck);

    const shaped = actions.shapeTeam("ws-1", "team-1", EVEN_FROM_CRUMB);
    expect(requestFocus).toHaveBeenCalledExactlyOnceWith("pane-2");

    deck.dispatch({ type: "selectPane", wsId: "ws-1", paneId: "pane-3" });
    answer({ kind: "done", outcome: { kind: "applied", step: { kind: "evenGrid" } } });
    await shaped;
    expect(requestFocus).toHaveBeenCalledTimes(1);
  });

  it("gives the keyboard to the pane the person sees selected, though the deck stored none: a member on loan alone on its grid", async () => {
    const deck = deckWith({ focus: ["pane-3"], minimized: ["pane-1", "pane-2", "pane-3"] });
    const requestFocus = vi.fn();
    const actions = createPaneViewActions(stageOn(deck), { requestFocus }, deck);

    await actions.shapeTeam("ws-1", "team-1", EVEN_FROM_CRUMB);

    expect(requestFocus).toHaveBeenCalledExactlyOnceWith("pane-3");
  });

  it("asks nothing at the cards level, where nothing is selected: the team its card opens gives its pane the keyboard as it comes into view", async () => {
    const deck = deckWith({ teamOpen: undefined }, true);
    const requestFocus = vi.fn();
    const actions = createPaneViewActions(stageOn(deck), { requestFocus }, deck);

    await actions.shapeTeam("ws-1", "team-2", { intent: { kind: "evenGrid" }, asker: "card" });

    expect(deck.getSnapshot().viewByWs["ws-1"]).toMatchObject({ teamOpen: "team-2", select: "pane-2" });
    expect(requestFocus).not.toHaveBeenCalled();
  });
});

describe("inFrontOn — a pane brought in front of the person", () => {
  it("puts its workspace on screen first, then brings the pane, then selects it last", () => {
    const deck = deckWith({ select: "pane-1" });
    const taken: string[] = [];
    const steps = {
      ...stepsOn(deck),
      selectWorkspace: (wsId: string) => taken.push(`workspace ${wsId}`),
      selectPane: (wsId: string, paneId: string) => taken.push(`select ${wsId} ${paneId}`),
    };

    inFrontOn(steps, "ws-1", "pane-2", (_, wsId, paneId) => taken.push(`bring ${wsId} ${paneId}`));

    expect(taken).toEqual(["workspace ws-1", "bring ws-1 pane-2", "select ws-1 pane-2"]);
  });

  it("puts the workspace on screen and selects the pane even where its show selects nothing — a pane on its grid already", () => {
    // ws-2 on screen in front of ws-1, whose pane-3 stands on the open grid
    // unselected: the show takes nothing off it.
    const deck = deckWith({ select: "pane-1" });
    deck.dispatch({ type: "createWorkspace", workspace: teamedWorkspace("ws-2", ["pane-9"], "team-9"), at: "2026-01-01T00:00:00.000Z" });
    expect(deck.getSnapshot().activeId).toBe("ws-2");

    inFrontOn(stepsOn(deck), "ws-1", "pane-3", showOn);

    expect(deck.getSnapshot().activeId).toBe("ws-1");
    expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-3" });
  });
});

describe("PaneActivation", () => {
  /** Each step of an activation, in the order taken. */
  function rig(step: StageStep["kind"]) {
    const taken: string[] = [];
    const written = (name: string) => async (wsId: string, id: string): Promise<StageStep> => {
      taken.push(`${name} ${wsId} ${id}`);
      return { kind: step };
    };
    const activation = createPaneActivation(
      { enterTeam: written("enter"), show: written("show"), reveal: written("reveal") },
      { selectWorkspace: (wsId) => taken.push(`workspace ${wsId}`) },
      { requestFocus: (paneId) => taken.push(`keyboard ${paneId}`) },
    );
    return { activation, taken };
  }

  it("opens the team first, and brings its workspace forward once it is written open", async () => {
    const { activation, taken } = rig("done");
    await activation.activateTeam("ws-2", "team-2");
    expect(taken).toEqual(["enter ws-2 team-2", "workspace ws-2"]);
  });

  it("shows the pane to the person — its workspace and selection the show's own write — and gives it the keyboard once the show is written", async () => {
    const { activation, taken } = rig("done");
    expect(await activation.showPane("ws-2", "pane-3")).toBe(true);
    expect(taken).toEqual(["show ws-2 pane-3", "keyboard pane-3"]);
  });

  it("reveals the pane for an agent — its workspace and selection the reveal's own write — and gives it the keyboard once the reveal is written", async () => {
    const { activation, taken } = rig("done");
    expect(await activation.revealPane("ws-2", "pane-3")).toBe(true);
    expect(taken).toEqual(["reveal ws-2 pane-3", "keyboard pane-3"]);
  });

  it.each(["failed", "gone"] as const)("goes no further than the stage wrote: %s", async (step) => {
    const team = rig(step);
    await team.activation.activateTeam("ws-2", "team-2");
    expect(team.taken).toEqual(["enter ws-2 team-2"]);

    const shown = rig(step);
    expect(await shown.activation.showPane("ws-2", "pane-3")).toBe(false);
    expect(shown.taken).toEqual(["show ws-2 pane-3"]);

    const revealed = rig(step);
    expect(await revealed.activation.revealPane("ws-2", "pane-3")).toBe(false);
    expect(revealed.taken).toEqual(["reveal ws-2 pane-3"]);
  });
});
