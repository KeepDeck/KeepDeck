import { describe, expect, it, vi } from "vitest";
import { deckWith, type ReducedDeck } from "./deckSteps.test-support";
import { createPaneActivation, createPaneViewActions, inFrontOn, type StageStep } from "./paneViewActions";
import type { ShapeAsk, ShapeResult } from "./stage/afterShape";

/** The stage's maximize: written on `deck` and done — or, `failing`, not
 * written and failed. */
const stageOn = (deck: ReducedDeck, failing = false) => ({
  flipMaximized: async (projectId: string, paneId: string): Promise<StageStep> => {
    if (failing) return { kind: "failed" };
    deck.dispatch({ type: "toggleFocus", projectId, paneId });
    return { kind: "done" };
  },
  /** Keep on the stage, written on `deck` as the stage's keep writes it. */
  keep: async (projectId: string, paneId: string): Promise<StageStep> => {
    if (failing) return { kind: "failed" };
    deck.dispatch({ type: "toggleMinimize", projectId, paneId });
    return { kind: "done" };
  },
  /** A shape asked, and the view after it written as a card's item writes
   * it — the team opened, and its selection with it — or the stage's
   * answer `failing`. */
  shape: async (projectId: string, teamId: string, ask: ShapeAsk): Promise<ShapeResult> => {
    if (failing) return { kind: "failed", fault: { kind: "unreachable" }, outcome: { kind: "unchanged" } };
    if (ask.asker === "card") deck.dispatch({ type: "openTeam", projectId, teamId });
    return { kind: "done", outcome: { kind: "applied", step: { kind: "evenGrid" } } };
  },
});
const EVEN_FROM_CRUMB: ShapeAsk = { intent: { kind: "evenGrid" }, asker: "crumb" };

describe("PaneViewActions", () => {
  it("requests terminal focus after every maximize transition", async () => {
    const deck = deckWith({ select: "pane-1" });
    const observedLayouts: Array<readonly string[] | undefined> = [];
    const requestFocus = vi.fn(() =>
      observedLayouts.push(deck.getSnapshot().viewByProject["ws-1"]?.focus),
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

    expect(deck.getSnapshot().viewByProject["ws-1"]?.focus).toBeUndefined();
    expect(requestFocus).not.toHaveBeenCalled();
  });
});

describe("PaneViewActions.keep — Keep on the stage from a header", () => {
  it("gives the keyboard back to the pane once its reason is off — its button took it", async () => {
    // pane-2 minimized, on loan to the maximize.
    const deck = deckWith({ select: "pane-2", focus: ["pane-2"], minimized: ["pane-2"] });
    const minimizedAtFocus: Array<readonly string[] | undefined> = [];
    const requestFocus = vi.fn(() => minimizedAtFocus.push(deck.getSnapshot().viewByProject["ws-1"]?.minimized));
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
  it("uses the keyboard target at each Focus click without changing the shared menu intent", async () => {
    const deck = deckWith({ select: "pane-2" });
    const stage = stageOn(deck);
    const shape = vi.spyOn(stage, "shape");
    const actions = createPaneViewActions(stage, { requestFocus: vi.fn() }, deck);
    const focus: ShapeAsk = { asker: "crumb", intent: { kind: "leadOthers" } };
    await actions.shapeTeam("ws-1", "team-1", focus);
    deck.dispatch({ type: "selectPane", projectId: "ws-1", paneId: "pane-3" });
    await actions.shapeTeam("ws-1", "team-1", focus);

    expect(shape.mock.calls.map(([, , ask]) => ask.intent)).toEqual([
      { kind: "leadOthers", selected: "pane-2" },
      { kind: "leadOthers", selected: "pane-3" },
    ]);
    expect(focus.intent).toEqual({ kind: "leadOthers" });
  });

  it("gives the keyboard back to the pane selected as the item is chosen — the ⋯ took it — and asks nothing once the answer comes, by when the person may be typing elsewhere", async () => {
    const deck = deckWith({ select: "pane-2" });
    const requestFocus = vi.fn();
    let answer: (result: ShapeResult) => void = () => {};
    const stage = { ...stageOn(deck), shape: () => new Promise<ShapeResult>((resolve) => (answer = resolve)) };
    const actions = createPaneViewActions(stage, { requestFocus }, deck);

    const shaped = actions.shapeTeam("ws-1", "team-1", EVEN_FROM_CRUMB);
    expect(requestFocus).toHaveBeenCalledExactlyOnceWith("pane-2");

    deck.dispatch({ type: "selectPane", projectId: "ws-1", paneId: "pane-3" });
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

    expect(deck.getSnapshot().viewByProject["ws-1"]).toMatchObject({ teamOpen: "team-2", select: "pane-2" });
    expect(requestFocus).not.toHaveBeenCalled();
  });
});

describe("inFrontOn — a pane brought in front of the person", () => {
  it("puts its project on screen first, then brings the pane, then selects it last", () => {
    const deck = deckWith({ select: "pane-1" });
    const taken: string[] = [];
    const steps = {
      getSnapshot: deck.getSnapshot,
      open: (projectId: string, teamId: string) => taken.push(`open ${projectId} ${teamId}`),
      unminimize: (projectId: string, paneId: string) => taken.push(`unminimize ${projectId} ${paneId}`),
      unsuspend: (projectId: string, paneId: string) => taken.push(`unsuspend ${projectId} ${paneId}`),
      spotlight: (projectId: string, paneId: string) => taken.push(`spotlight ${projectId} ${paneId}`),
      selectProject: (projectId: string) => taken.push(`project ${projectId}`),
      selectPane: (projectId: string, paneId: string) => taken.push(`select ${projectId} ${paneId}`),
    };

    inFrontOn(steps, "ws-1", "pane-2", (_, projectId, paneId) => taken.push(`bring ${projectId} ${paneId}`));

    expect(taken).toEqual(["project ws-1", "bring ws-1 pane-2", "select ws-1 pane-2"]);
  });
});

describe("PaneActivation", () => {
  /** Each step of an activation, in the order taken. */
  function rig(step: StageStep["kind"]) {
    const taken: string[] = [];
    const written = (name: string) => async (projectId: string, id: string): Promise<StageStep> => {
      taken.push(`${name} ${projectId} ${id}`);
      return { kind: step };
    };
    const activation = createPaneActivation(
      { enterTeam: written("enter"), show: written("show"), reveal: written("reveal") },
      { selectProject: (projectId) => taken.push(`project ${projectId}`) },
      { requestFocus: (paneId) => taken.push(`keyboard ${paneId}`) },
    );
    return { activation, taken };
  }

  it("opens the team first, and brings its project forward once it is written open", async () => {
    const { activation, taken } = rig("done");
    await activation.activateTeam("ws-2", "team-2");
    expect(taken).toEqual(["enter ws-2 team-2", "project ws-2"]);
  });

  it("shows the pane to the person — its project and selection the show's own write — and gives it the keyboard once the show is written", async () => {
    const { activation, taken } = rig("done");
    expect(await activation.showPane("ws-2", "pane-3")).toBe(true);
    expect(taken).toEqual(["show ws-2 pane-3", "keyboard pane-3"]);
  });

  it("reveals the pane for an agent — its project and selection the reveal's own write — and gives it the keyboard once the reveal is written", async () => {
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
