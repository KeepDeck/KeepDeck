import { describe, expect, it } from "vitest";
import type { Workspace, WorkspaceView } from "../../domain/deck";
import { deckState, team, teamedWorkspace } from "../../domain/deck/reducer.testSupport";
import { aloneOnGrid, askOf, firstSizeKey, frameKey, stageAsks, teamAsk, tileAskOf } from "./frameKey";

/** `ws-1` with two teams: team-1 holds pane-1, pane-3 and pane-4, team-2
 * holds pane-2 — interleaved in the deck, as joins and forks leave them. */
const mixed = (): Workspace => {
  const ws = teamedWorkspace("ws-1", ["pane-1", "pane-2", "pane-3", "pane-4"]);
  return {
    ...ws,
    teams: [team("team-1"), team("team-2")],
    panes: ws.panes.map((pane) =>
      pane.id === "pane-2" ? { ...pane, team: { teamId: "team-2", role: "lead", roleId: null } } : pane,
    ),
  };
};

const open = (view: WorkspaceView = {}): WorkspaceView => ({ teamOpen: "team-1", ...view });

describe("askOf", () => {
  it("asks for the open team's members in the deck's order, and none of another team's", () => {
    expect(askOf(mixed(), open())).toEqual({
      team: "team-1",
      members: ["pane-1", "pane-3", "pane-4"],
      view: { hidden: [], maximized: null },
    });
    expect(askOf(mixed(), { teamOpen: "team-2" })?.members).toEqual(["pane-2"]);
  });

  it("keeps off the grid the members minimized by hand and those asleep in the tray, in the deck's order", () => {
    expect(askOf(mixed(), open({ minimized: ["pane-4"] }))?.view.hidden).toEqual(["pane-4"]);
    expect(askOf(mixed(), open({ suspendedTray: ["pane-3"] }))?.view.hidden).toEqual(["pane-3"]);
    expect(askOf(mixed(), open({ minimized: ["pane-4"], suspendedTray: ["pane-1"] }))?.view.hidden).toEqual([
      "pane-1",
      "pane-4",
    ]);
    // Another team's pane hidden is not this team's business.
    expect(askOf(mixed(), open({ minimized: ["pane-2"] }))?.view.hidden).toEqual([]);
  });

  it("shows alone the member the spotlight names while more than one is on the grid", () => {
    expect(askOf(mixed(), open({ focus: ["pane-3"] }))?.view.maximized).toBe("pane-3");
    // Every team's spotlight is in one list: the one on this grid answers.
    expect(askOf(mixed(), open({ focus: ["pane-2", "pane-4"] }))?.view.maximized).toBe("pane-4");
    // A spotlight on a member a reason hides: on loan to the maximize, it
    // stands on the grid, shown alone.
    expect(askOf(mixed(), open({ focus: ["pane-3"], minimized: ["pane-3"] }))?.view).toEqual({
      hidden: [],
      maximized: "pane-3",
    });
    expect(askOf(mixed(), open({ focus: ["pane-3"], minimized: ["pane-1", "pane-3"] }))?.view).toEqual({
      hidden: ["pane-1"],
      maximized: "pane-3",
    });
  });

  it("shows nobody alone when one member is left on the grid", () => {
    const view = open({ focus: ["pane-4"], minimized: ["pane-1"], suspendedTray: ["pane-3"] });
    expect(askOf(mixed(), view)?.view).toEqual({ hidden: ["pane-1", "pane-3"], maximized: null });
  });

  it("asks for nothing at the cards level, nor for a team the workspace no longer has", () => {
    expect(askOf(mixed(), undefined)).toBeNull();
    expect(askOf(mixed(), {})).toBeNull();
    expect(askOf(mixed(), { teamOpen: "team-9" })).toBeNull();
  });
});

describe("teamAsk", () => {
  it("asks for a team the stage does not have open as the stage would show it: its members, those off the grid", () => {
    // team-2 is not open; team-1 is.
    expect(teamAsk(mixed(), open(), "team-2")).toEqual({ team: "team-2", members: ["pane-2"], view: { hidden: [], maximized: null } });
    expect(teamAsk(mixed(), { minimized: ["pane-4"], suspendedTray: ["pane-1"] }, "team-1")).toEqual({
      team: "team-1",
      members: ["pane-1", "pane-3", "pane-4"],
      view: { hidden: ["pane-1", "pane-4"], maximized: null },
    });
  });

  it("shows alone only a member of its own team: another team's spotlight is not its", () => {
    expect(teamAsk(mixed(), { focus: ["pane-2"] }, "team-1").view.maximized).toBeNull();
    expect(teamAsk(mixed(), { focus: ["pane-2", "pane-3"] }, "team-1").view.maximized).toBe("pane-3");
  });

  it("is what the stage asks for its open team", () => {
    const view = open({ minimized: ["pane-4"], focus: ["pane-3"] });
    expect(askOf(mixed(), view)).toEqual(teamAsk(mixed(), view, "team-1"));
  });
});

describe("aloneOnGrid", () => {
  it("is a grid of one member, or of none — and not one a maximize shows alone with others behind it", () => {
    expect(aloneOnGrid(teamAsk(mixed(), {}, "team-2"))).toBe(true);
    expect(aloneOnGrid(teamAsk(mixed(), { minimized: ["pane-1", "pane-4"] }, "team-1"))).toBe(true);
    expect(aloneOnGrid(teamAsk(mixed(), { minimized: ["pane-1", "pane-3", "pane-4"] }, "team-1"))).toBe(true);
    expect(aloneOnGrid(teamAsk(mixed(), { minimized: ["pane-4"] }, "team-1"))).toBe(false);
    expect(aloneOnGrid(teamAsk(mixed(), { focus: ["pane-3"] }, "team-1"))).toBe(false);
  });
});

describe("tileAskOf", () => {
  it("shares the size inputs across a team and tracks changes to the frame, stage and window", () => {
    const ws = mixed();
    const view = open();
    const stage = { area: { width: 900, height: 600 }, n: 1 };
    const key = firstSizeKey(ws, view, "team-1", stage, 0);
    expect(firstSizeKey(ws, view, "team-1", { ...stage }, 0)).toBe(key);
    expect(firstSizeKey(ws, view, "team-1", stage, 1)).not.toBe(key);
    expect(firstSizeKey(ws, view, "team-1", null, 0)).not.toBe(key);
    expect(firstSizeKey(ws, view, "team-2", stage, 0)).not.toBe(key);
    expect(firstSizeKey(ws, open({ minimized: ["pane-3"] }), "team-1", stage, 0)).not.toBe(key);
    expect(firstSizeKey({ ...ws, panes: [...ws.panes].reverse() }, view, "team-1", stage, 0)).not.toBe(key);
  });

  const measure = { area: { width: 800, height: 500 }, n: 3 };

  it("asks for the pane's tile in its own team's frame, open or not, with the stage as measured", () => {
    const ws = mixed();
    const pane = ws.panes.find(({ id }) => id === "pane-2");
    if (!pane) throw new Error("no pane-2");
    // team-1 is open; pane-2 is on team-2.
    expect(tileAskOf(ws, open(), pane, measure)).toEqual({ ...teamAsk(ws, open(), "team-2"), pane: "pane-2", stage: measure });
    expect(tileAskOf(ws, open(), pane, null)).toMatchObject({ team: "team-2", stage: null });
  });
});

describe("stageAsks", () => {
  it("asks once for each workspace on the stage with a team open, in the deck's order, keyed by its ask", () => {
    const one = mixed();
    const two = teamedWorkspace("ws-2", ["pane-5"], "team-3");
    const cards = teamedWorkspace("ws-3", ["pane-6"], "team-4");
    const state = deckState({
      workspaces: [one, two, cards],
      activeId: "ws-2",
      viewByWs: { "ws-1": open({ minimized: ["pane-1"] }), "ws-2": { teamOpen: "team-3" } },
    });
    const first = askOf(one, state.viewByWs["ws-1"]);
    const second = askOf(two, state.viewByWs["ws-2"]);
    if (first === null || second === null) throw new Error("no ask for an open team");
    expect(stageAsks(state)).toEqual([
      { workspaceId: "ws-1", ask: first, key: frameKey(first) },
      { workspaceId: "ws-2", ask: second, key: frameKey(second) },
    ]);
  });

  it("asks nothing for an archived workspace: it is not on the stage", () => {
    const archived: Workspace = { ...mixed(), archived: { at: "2026-01-01T00:00:00Z", phase: "archived" } };
    expect(stageAsks(deckState({ workspaces: [archived], viewByWs: { "ws-1": open() } }))).toEqual([]);
  });
});

describe("frameKey", () => {
  const keyOf = (ws: Workspace, view: WorkspaceView) => {
    const ask = askOf(ws, view);
    if (ask === null) throw new Error("no ask for an open team");
    return frameKey(ask);
  };

  it("is the same whatever is selected, however a pane or the workspace is named, wherever the dock is", () => {
    const base = keyOf(mixed(), open({ minimized: ["pane-4"], focus: ["pane-3"] }));
    const renamed: Workspace = {
      ...mixed(),
      name: "elsewhere",
      panes: mixed().panes.map((pane) => ({ ...pane, name: `named ${pane.id}`, autoTitle: "busy" })),
    };
    const chrome = open({ minimized: ["pane-4"], focus: ["pane-3"], select: "pane-1", dock: true, dockTab: "files" });
    expect(keyOf(renamed, chrome)).toBe(base);
  });

  it("tells apart every part of the ask: the team, its members and their order, who is hidden, who is alone", () => {
    const base = keyOf(mixed(), open());
    const reordered: Workspace = { ...mixed(), panes: [...mixed().panes].reverse() };
    const keys = [
      base,
      keyOf(reordered, open()),
      keyOf(mixed(), open({ minimized: ["pane-1"] })),
      keyOf(mixed(), open({ focus: ["pane-1"] })),
      keyOf(mixed(), { teamOpen: "team-2" }),
    ];
    expect(new Set(keys).size).toBe(keys.length);
  });
});
