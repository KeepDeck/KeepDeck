import { describe, expect, it } from "vitest";
import { ALL_TEAMS, deckReducer, type DeckState } from "./reducer";
import { createWorkspaceInstance } from "../workspaceInstance";
import {
  deckState as state,
  team,
  teamedWorkspace as tws,
  workspace as ws,
} from "./reducer.testSupport";
import type { Workspace } from "./workspaces";

/** The view of a workspace with `team-1` open — where a highlight lives. */
const open = (view: Record<string, unknown> = {}) => ({ teamOpen: "team-1", ...view });

describe("deckReducer createWorkspace", () => {
  it("rejects a duplicate live id", () => {
    const start = state({
      workspaces: [ws("a", ["a-1"])],
      activeId: "a",
      viewByWs: { a: { select: "a-1" } },
    });

    expect(
      deckReducer(start, { type: "createWorkspace", workspace: ws("a", ["other-pane"]), at: "2026-01-01T00:00:00.000Z" }),
    ).toBe(start);
  });
});

describe("deckReducer createTeam", () => {
  it("writes the team the lifecycle placed, and refuses a name a team here holds", () => {
    const start = state({
      workspaces: [
        {
          ...ws("a", []),
          teams: [{ id: "team-1", name: "api", location: { kind: "attached", cwd: "/wt/1" } }],
        },
      ],
      activeId: "a",
    });
    const next = deckReducer(start, {
      type: "createTeam",
      wsId: "a",
      team: { id: "team-2", name: "web", location: { kind: "attached", cwd: "/wt/1" } },
    });
    expect(next.workspaces[0].teams?.map((t) => t.id)).toEqual(["team-1", "team-2"]);
    const named = deckReducer(start, {
      type: "createTeam",
      wsId: "a",
      team: { id: "team-3", name: "API", location: { kind: "attached", cwd: "/wt/3" } },
    });
    // The SAME state back: the transform refuses on its own.
    expect(named).toBe(start);
  });
});

describe("deckReducer closeAgent", () => {
  it("removes the pane and drops its maximize — the highlight is not the deck's to move", () => {
    const next = deckReducer(
      state({
        workspaces: [tws("a", ["a-1", "a-2"])],
        activeId: "a",
        viewByWs: { a: open({ focus: ["a-1"] }) },
      }),
      { type: "closeAgent", wsId: "a", paneId: "a-1", at: "2026-01-01T00:00:00.000Z" },
    );
    expect(next.workspaces[0].panes.map((p) => p.id)).toEqual(["a-2"]);
    // The maximize (a-1) is gone; where the highlight goes is the stage's
    // (presentation/stage/selection).
    expect(next.viewByWs).toEqual({ a: open() });
  });

  it("leaves the team open when its last pane is closed", () => {
    const next = deckReducer(
      state({ workspaces: [tws("a", ["a-1"])], activeId: "a", viewByWs: { a: open() } }),
      { type: "closeAgent", wsId: "a", paneId: "a-1", at: "2026-01-01T00:00:00.000Z" },
    );
    expect(next.workspaces[0].panes).toEqual([]);
    // An empty team is still a team, and leaving it is the person's own
    // step (or a disband).
    expect(next.viewByWs).toEqual({ a: open() });
  });

  it("keeps selection but clears a maximize that no longer resolves (solo survivor)", () => {
    // Focus left on a now-solo workspace is masked (solo never maximizes)
    // but would spring back on the NEXT added pane, rendering it minimized
    // and invisible — the reducer must not produce that state.
    const next = deckReducer(
      state({
        workspaces: [tws("a", ["a-1", "a-2"])],
        activeId: "a",
        viewByWs: { a: open({ focus: ["a-2"], select: "a-2" }) },
      }),
      { type: "closeAgent", wsId: "a", paneId: "a-1", at: "2026-01-01T00:00:00.000Z" },
    );
    // Selection kept; the now-unresolvable maximize is dropped.
    expect(next.viewByWs).toEqual({ a: open({ select: "a-2" }) });
  });

  it("keeps a maximize that still resolves over the survivors", () => {
    const next = deckReducer(
      state({
        workspaces: [tws("a", ["a-1", "a-2", "a-3"])],
        activeId: "a",
        viewByWs: { a: open({ focus: ["a-2"], select: "a-2" }) },
      }),
      { type: "closeAgent", wsId: "a", paneId: "a-3", at: "2026-01-01T00:00:00.000Z" },
    );
    expect(next.viewByWs).toEqual({ a: open({ focus: ["a-2"], select: "a-2" }) });
  });
});

/** Two teams: a-1 on team-1, a-2 and a-3 on team-2. */
const twoTeams = (): Workspace => ({
  ...tws("a", ["a-1", "a-2", "a-3"]),
  teams: [team("team-1"), team("team-2")],
  panes: [
    { id: "a-1", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "lead" } },
    { id: "a-2", agentType: "claude", team: { roleId: null, teamId: "team-2", role: "lead" } },
    { id: "a-3", agentType: "claude", team: { roleId: null, teamId: "team-2", role: "impl-1" } },
  ],
});

describe("deckReducer openTeam / closeTeam", () => {
  const at = "2026-01-01T00:00:00.000Z";

  it("opens a team: the stage's level, and nothing else — where the highlight lands is the stage's", () => {
    const next = deckReducer(
      state({ workspaces: [twoTeams()], activeId: "a", viewByWs: { a: { minimized: ["a-2"] } } }),
      { type: "openTeam", wsId: "a", teamId: "team-2" },
    );
    expect(next.viewByWs).toEqual({ a: { teamOpen: "team-2", minimized: ["a-2"] } });
  });

  it("keeps each team's spotlight: going to another team and back finds it as it was left", () => {
    // The bug: team-1's maximized lead came back as a plain grid.
    const start = state({ workspaces: [twoTeams()], activeId: "a", viewByWs: { a: { teamOpen: "team-1", focus: ["a-1"] } } });
    const away = deckReducer(start, { type: "openTeam", wsId: "a", teamId: "team-2" });
    expect(away.viewByWs).toEqual({ a: { teamOpen: "team-2", focus: ["a-1"] } });
    // Maximizing on team-2 is team-2's own: team-1's spotlight is not touched.
    const both = deckReducer(away, { type: "toggleFocus", wsId: "a", paneId: "a-3" });
    expect(both.viewByWs.a.focus).toEqual(["a-1", "a-3"]);
    const back = deckReducer(both, { type: "openTeam", wsId: "a", teamId: "team-1" });
    expect(back.viewByWs).toEqual({ a: { teamOpen: "team-1", focus: ["a-1", "a-3"] } });
    // And by way of the cards.
    const cards = deckReducer(start, { type: "closeTeam", wsId: "a" });
    expect(deckReducer(cards, { type: "openTeam", wsId: "a", teamId: "team-1" }).viewByWs.a.focus).toEqual(["a-1"]);
  });

  it("toggleFocus moves a team's spotlight between its own members and gives it back", () => {
    const start = state({ workspaces: [twoTeams()], activeId: "a", viewByWs: { a: { teamOpen: "team-2", focus: ["a-1", "a-2"] } } });
    const moved = deckReducer(start, { type: "toggleFocus", wsId: "a", paneId: "a-3" });
    expect(moved.viewByWs.a.focus).toEqual(["a-1", "a-3"]);
    const off = deckReducer(moved, { type: "toggleFocus", wsId: "a", paneId: "a-3" });
    expect(off.viewByWs.a.focus).toEqual(["a-1"]);
    // A pane the workspace does not have changes nothing.
    expect(deckReducer(start, { type: "toggleFocus", wsId: "a", paneId: "a-9" })).toBe(start);
  });

  it("restoring a minimized pane only takes it off the list: no team's spotlight is touched", () => {
    // Ending its grid's maximize is the "back" of presentation's.
    const next = deckReducer(
      state({
        workspaces: [twoTeams()],
        activeId: "a",
        viewByWs: { a: { teamOpen: "team-2", focus: ["a-1", "a-2"], minimized: ["a-3"] } },
      }),
      { type: "toggleMinimize", wsId: "a", paneId: "a-3" },
    );
    expect(next.viewByWs).toEqual({ a: { teamOpen: "team-2", focus: ["a-1", "a-2"] } });
  });

  it("closing a member drops the spotlight of a team left with one pane, and keeps another team's", () => {
    // a-1 alone on team-1 is a stale key a hand edit could leave; a-2 is
    // team-2's spotlight until a-3 goes and leaves it solo.
    const next = deckReducer(
      state({ workspaces: [twoTeams()], activeId: "a", viewByWs: { a: { teamOpen: "team-2", focus: ["a-2"] } } }),
      { type: "closeAgent", wsId: "a", paneId: "a-3", at },
    );
    expect(next.viewByWs.a?.focus).toBeUndefined();
    const kept = deckReducer(
      state({
        workspaces: [{ ...twoTeams(), panes: [...twoTeams().panes, { id: "a-4", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "impl-1" } }] }],
        activeId: "a",
        viewByWs: { a: { teamOpen: "team-2", focus: ["a-1", "a-2"] } },
      }),
      { type: "closeAgent", wsId: "a", paneId: "a-3", at },
    );
    expect(kept.viewByWs.a?.focus).toEqual(["a-1"]);
  });

  it("refuses a team the workspace does not have, with the same state", () => {
    const start = state({ workspaces: [twoTeams()], activeId: "a" });
    expect(deckReducer(start, { type: "openTeam", wsId: "a", teamId: "team-404" })).toBe(start);
    expect(deckReducer(start, { type: "openTeam", wsId: "b", teamId: "team-1" })).toBe(start);
  });

  it("closeTeam returns to the cards: no team open, nothing highlighted, the dock as it was", () => {
    const next = deckReducer(
      state({
        workspaces: [twoTeams()],
        activeId: "a",
        viewByWs: { a: { teamOpen: "team-2", select: "a-2", dock: true } },
      }),
      { type: "closeTeam", wsId: "a" },
    );
    expect(next.viewByWs).toEqual({ a: { dock: true } });
    // A view with nothing else in it is pruned, like every other emptying.
    const pruned = deckReducer(
      state({ workspaces: [twoTeams()], activeId: "a", viewByWs: { a: { teamOpen: "team-2", select: "a-2" } } }),
      { type: "closeTeam", wsId: "a" },
    );
    expect(pruned.viewByWs).toEqual({});
  });

  it("dissolving the open team is the way back to the cards; another team's dissolve is not", () => {
    // Only a team with nobody on it dissolves: team-2 once its members are gone.
    const emptied = { ...twoTeams(), panes: [{ id: "a-1", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "lead" } }] };
    const back = deckReducer(
      state({ workspaces: [emptied], activeId: "a", viewByWs: { a: { teamOpen: "team-2" } } }),
      { type: "dissolveTeam", wsId: "a", teamId: "team-2" },
    );
    expect(back.workspaces[0].teams?.map((candidate) => candidate.id)).toEqual(["team-1"]);
    expect(back.viewByWs).toEqual({});

    const elsewhere = deckReducer(
      state({ workspaces: [emptied], activeId: "a", viewByWs: { a: { teamOpen: "team-1", select: "a-1" } } }),
      { type: "dissolveTeam", wsId: "a", teamId: "team-2" },
    );
    expect(elsewhere.viewByWs).toEqual({ a: { teamOpen: "team-1", select: "a-1" } });
    // A refused dissolve (members on it) changes nothing, view included.
    const start = state({ workspaces: [twoTeams()], activeId: "a", viewByWs: { a: { teamOpen: "team-2" } } });
    expect(deckReducer(start, { type: "dissolveTeam", wsId: "a", teamId: "team-2" })).toBe(start);
    void at;
  });
});

describe("deckReducer closeWorkspace", () => {
  it("removes the workspace, re-resolves active, and cleans its focus + selection", () => {
    const next = deckReducer(
      state({
        workspaces: [ws("a", ["a-1"]), ws("b", ["b-1", "b-2"])],
        activeId: "a",
        viewByWs: { a: { focus: ["a-1"], select: "a-1" } },
      }),
      { type: "closeWorkspace", id: "a", at: "2026-01-01T00:00:00.000Z" },
    );
    expect(next.workspaces.map((w) => w.id)).toEqual(["b"]);
    expect(next.activeId).toBe("b");
    // The closed workspace's whole view goes; the new active gets no
    // default selection — it opens at its cards, where no pane is in front
    // of the person.
    expect(next.viewByWs).toEqual({});
  });

  it("empties everything when the last workspace closes", () => {
    const next = deckReducer(
      state({
        workspaces: [ws("a", ["a-1"])],
        activeId: "a",
        viewByWs: { a: { select: "a-1" } },
      }),
      { type: "closeWorkspace", id: "a", at: "2026-01-01T00:00:00.000Z" },
    );
    expect(next.workspaces).toEqual([]);
    expect(next.activeId).toBe("");
    expect(next.viewByWs).toEqual({});
  });

  it("drops the closed workspace's whole view (dock included) in one go", () => {
    const next = deckReducer(
      state({
        workspaces: [ws("a", ["a-1"]), ws("b", ["b-1"])],
        activeId: "a",
        viewByWs: { a: { dock: true, dockTab: "p:t" }, b: { dock: true } },
      }),
      { type: "closeWorkspace", id: "a", at: "2026-01-01T00:00:00.000Z" },
    );
    // a — dock AND dock tab — is gone; b keeps its dock.
    expect(next.viewByWs).toEqual({ b: { dock: true } });
  });
});

describe("deckReducer dock (per workspace)", () => {
  it("toggleDock opens one workspace's dock without touching the others", () => {
    const next = deckReducer(
      state({ workspaces: [ws("a", ["a-1"]), ws("b", ["b-1"])], activeId: "a" }),
      { type: "toggleDock", wsId: "a" },
    );
    expect(next.viewByWs).toEqual({ a: { dock: true } });
  });

  it("toggleDock on an open dock removes the entry (absent = closed)", () => {
    const next = deckReducer(
      state({
        workspaces: [ws("a", ["a-1"]), ws("b", ["b-1"])],
        activeId: "a",
        viewByWs: { a: { dock: true }, b: { dock: true } },
      }),
      { type: "toggleDock", wsId: "a" },
    );
    // a's view empties (dock was its only field) → pruned; b untouched.
    expect(next.viewByWs).toEqual({ b: { dock: true } });
  });

  it("toggleDock leaves the picked dock tab intact when only closing", () => {
    const next = deckReducer(
      state({
        workspaces: [ws("a", ["a-1"])],
        activeId: "a",
        viewByWs: { a: { dock: true, dockTab: "keepdeck.files:tree" } },
      }),
      { type: "toggleDock", wsId: "a" },
    );
    // The tab a workspace last looked at survives closing the dock, so
    // reopening returns to it.
    expect(next.viewByWs).toEqual({ a: { dockTab: "keepdeck.files:tree" } });
  });
});

describe("deckReducer setDockTab (remembered per workspace)", () => {
  it("records the picked tab on the workspace's view", () => {
    const next = deckReducer(
      state({ workspaces: [ws("a", ["a-1"])], activeId: "a" }),
      { type: "setDockTab", wsId: "a", tabId: "keepdeck.run:presets" },
    );
    expect(next.viewByWs).toEqual({ a: { dockTab: "keepdeck.run:presets" } });
  });

  it("keeps each workspace's tab independent", () => {
    let next = deckReducer(
      state({ workspaces: [ws("a", ["a-1"]), ws("b", ["b-1"])], activeId: "a" }),
      { type: "setDockTab", wsId: "a", tabId: "p:one" },
    );
    next = deckReducer(next, { type: "setDockTab", wsId: "b", tabId: "p:two" });
    expect(next.viewByWs).toEqual({
      a: { dockTab: "p:one" },
      b: { dockTab: "p:two" },
    });
  });

  it("is a no-op (same state ref) when the tab is unchanged", () => {
    const start = state({
      workspaces: [ws("a", ["a-1"])],
      activeId: "a",
      viewByWs: { a: { dockTab: "p:one" } },
    });
    expect(
      deckReducer(start, { type: "setDockTab", wsId: "a", tabId: "p:one" }),
    ).toBe(start);
  });
});

describe("deckReducer teamShown (the teams last on screen, of every workspace)", () => {
  it("puts the team first, keeps an archived workspace's, and lets go of one that is gone", () => {
    const away: Workspace = { ...ws("b", ["b-1"]), archived: { phase: "archived", at: "2026-12-23T00:00:00Z" } };
    const start = state({ workspaces: [ws("a", ["a-1"]), away], activeId: "a", recentTeams: ["team-gone", "team-b"] });
    const shown = deckReducer(start, { type: "teamShown", teamId: "team-a" });
    expect(shown.recentTeams).toEqual(["team-a", "team-b"]);
    expect(deckReducer(shown, { type: "teamShown", teamId: "team-a" })).toBe(shown);
    expect(deckReducer(shown, { type: "teamShown", teamId: "team-gone" })).toBe(shown);
  });
});

describe("deckReducer setRecentTasks (the tasks opened last, a workspace's view)", () => {
  it("keeps the list of an open workspace, none being no entry, and writes nothing for one gone", () => {
    const start = state({ workspaces: [ws("a", ["a-1"])], activeId: "a" });
    const kept = deckReducer(start, { type: "setRecentTasks", wsId: "a", uids: ["u-2", "u-1"] });
    expect(kept.viewByWs).toEqual({ a: { recentTasks: ["u-2", "u-1"] } });
    expect(deckReducer(kept, { type: "setRecentTasks", wsId: "a", uids: [] }).viewByWs).toEqual({});
    expect(deckReducer(start, { type: "setRecentTasks", wsId: "gone", uids: ["u-1"] })).toBe(start);
  });
});

describe("deckReducer setTasksBy (what the Tasks list is grouped by, a workspace's view)", () => {
  it("keeps the choice of an open workspace, by status being no entry, and writes nothing for one gone", () => {
    const start = state({ workspaces: [ws("a", ["a-1"])], activeId: "a" });
    const kept = deckReducer(start, { type: "setTasksBy", wsId: "a", by: "parent" });
    expect(kept.viewByWs).toEqual({ a: { tasksBy: "parent" } });
    expect(deckReducer(kept, { type: "setTasksBy", wsId: "a", by: "status" }).viewByWs).toEqual({});
    expect(deckReducer(start, { type: "setTasksBy", wsId: "gone", by: "parent" })).toBe(start);
  });
});

describe("deckReducer setFoldedEpics (the Tasks list's folded epics, a workspace's view)", () => {
  it("keeps each workspace's folded epics on its own view; none folded is no entry", () => {
    let next = deckReducer(state({ workspaces: [ws("a", ["a-1"]), ws("b", ["b-1"])], activeId: "a" }), {
      type: "setFoldedEpics",
      wsId: "a",
      uids: ["u-1", "u-2"],
    });
    next = deckReducer(next, { type: "setFoldedEpics", wsId: "b", uids: ["u-9"] });
    expect(next.viewByWs).toEqual({ a: { foldedEpics: ["u-1", "u-2"] }, b: { foldedEpics: ["u-9"] } });
    expect(deckReducer(next, { type: "setFoldedEpics", wsId: "a", uids: [] }).viewByWs).toEqual({ b: { foldedEpics: ["u-9"] } });
  });

  it("writes nothing for a workspace the deck does not have, and they leave with their workspace", () => {
    const start = state({ workspaces: [ws("a", ["a-1"]), ws("b", ["b-1"])], activeId: "a" });
    expect(deckReducer(start, { type: "setFoldedEpics", wsId: "gone", uids: ["u-1"] })).toBe(start);
    const folded = deckReducer(start, { type: "setFoldedEpics", wsId: "b", uids: ["u-1"] });
    expect(deckReducer(folded, { type: "closeWorkspace", id: "b", at: "2026-10-07T00:00:00Z" }).viewByWs).not.toHaveProperty("b");
  });
});

describe("deckReducer setFoldedGroups (the groups a team's list folds, a workspace's view)", () => {
  it("keeps them for a team the workspace has, and drops them with the team", () => {
    const emptied = { ...twoTeams(), panes: twoTeams().panes.slice(0, 1) };
    const start = state({ workspaces: [emptied], activeId: "a" });
    expect(deckReducer(start, { type: "setFoldedGroups", wsId: "a", list: "team-gone", groups: ["todo"] })).toBe(start);
    expect(deckReducer(start, { type: "setFoldedGroups", wsId: "gone", list: "team-1", groups: ["todo"] })).toBe(start);
    const one = deckReducer(start, { type: "setFoldedGroups", wsId: "a", list: "team-1", groups: ["todo"] });
    const both = deckReducer(one, { type: "setFoldedGroups", wsId: "a", list: "team-2", groups: [] });
    expect(both.viewByWs).toEqual({ a: { foldedGroups: { "team-1": ["todo"], "team-2": [] } } });
    expect(deckReducer(both, { type: "dissolveTeam", wsId: "a", teamId: "team-2" }).viewByWs).toEqual({ a: { foldedGroups: { "team-1": ["todo"] } } });
  });
});

describe("deckReducer setFoldedGroups (the list of all teams)", () => {
  it("keeps its groups beside the teams' own, and when a team goes", () => {
    const start = state({ workspaces: [{ ...twoTeams(), panes: twoTeams().panes.slice(0, 1) }], activeId: "a" });
    const all = deckReducer(start, { type: "setFoldedGroups", wsId: "a", list: ALL_TEAMS, groups: ["done"] });
    const both = deckReducer(all, { type: "setFoldedGroups", wsId: "a", list: "team-2", groups: ["todo"] });
    expect(both.viewByWs).toEqual({ a: { foldedGroups: { all: ["done"], "team-2": ["todo"] } } });
    expect(deckReducer(both, { type: "dissolveTeam", wsId: "a", teamId: "team-2" }).viewByWs).toEqual({ a: { foldedGroups: { all: ["done"] } } });
    expect(deckReducer(start, { type: "setFoldedGroups", wsId: "gone", list: ALL_TEAMS, groups: ["done"] })).toBe(start);
  });
});

describe("deckReducer moveWorkspace", () => {
  it("reorders the workspaces, leaving active/selection untouched", () => {
    const next = deckReducer(
      state({
        workspaces: [ws("a", ["a-1"]), ws("b", ["b-1"]), ws("c", ["c-1"])],
        activeId: "a",
        viewByWs: { a: { select: "a-1" } },
      }),
      { type: "moveWorkspace", id: "a", place: { after: "c" } },
    );
    expect(next.workspaces.map((w) => w.id)).toEqual(["b", "c", "a"]);
    expect(next.activeId).toBe("a");
    expect(next.viewByWs).toEqual({ a: { select: "a-1" } });
  });

  it("returns the SAME state ref on a no-op move", () => {
    const start = state({
      workspaces: [ws("a", []), ws("b", [])],
      activeId: "a",
    });
    expect(
      deckReducer(start, { type: "moveWorkspace", id: "a", place: { before: "b" } }),
    ).toBe(start);
  });
});

describe("deckReducer selection", () => {
  it("selectWorkspace puts it on screen, its view as it was — the highlight it gets is the stage's", () => {
    const start = state({ workspaces: [tws("a", ["a-1", "a-2"]), tws("b", ["b-1"])], activeId: "b", viewByWs: { a: open() } });
    const next = deckReducer(start, { type: "selectWorkspace", id: "a" });
    expect([next.activeId, next.viewByWs]).toEqual(["a", { a: open() }]);
  });

  it("selectPane highlights a pane, and highlights none when it names none", () => {
    const start = state({ workspaces: [tws("a", ["a-1", "a-2"])], activeId: "a", viewByWs: { a: open() } });
    const selected = deckReducer(start, { type: "selectPane", wsId: "a", paneId: "a-2" });
    expect(selected.viewByWs).toEqual({ a: open({ select: "a-2" }) });
    expect(deckReducer(selected, { type: "selectPane", wsId: "a" }).viewByWs).toEqual({ a: open() });
    // The same state back when it changes nothing.
    expect(deckReducer(selected, { type: "selectPane", wsId: "a", paneId: "a-2" })).toBe(selected);
  });

  it("addAgentPane appends the pane and leaves the view alone — on the open team, under its maximize, on another team", () => {
    // What the person sees of a newcomer is its landing's, by who asked for
    // it (presentation/stage/landing): the deck only adds it.
    const settings: [string, DeckState, string][] = [
      ["the open team", state({ workspaces: [tws("a", ["a-1"])], activeId: "a", viewByWs: { a: open({ select: "a-1" }) } }), "team-1"],
      [
        "under the open team's maximize",
        state({ workspaces: [tws("a", ["a-1", "a-2"])], activeId: "a", viewByWs: { a: open({ select: "a-1", focus: ["a-1"] }) } }),
        "team-1",
      ],
      [
        "a team not open",
        state({ workspaces: [twoTeams()], activeId: "a", viewByWs: { a: { teamOpen: "team-2", focus: ["a-2"], select: "a-2" } } }),
        "team-1",
      ],
    ];
    for (const [where, before, teamId] of settings) {
      const next = deckReducer(before, {
        type: "addAgentPane",
        id: "a",
        pane: { id: "a-new", agentType: "claude", team: { roleId: null, teamId, role: "impl-9" } },
      });
      expect(next.workspaces[0].panes.map((p) => p.id), where).toEqual([...before.workspaces[0].panes.map((p) => p.id), "a-new"]);
      expect(next.viewByWs, where).toBe(before.viewByWs);
      expect(next.activeId, where).toBe(before.activeId);
    }
  });

  it("addAgentPane past sixteen still appends — the cap is the team's", () => {
    const full = Array.from({ length: 16 }, (_, i) => `a-${i}`);
    const next = deckReducer(
      state({ workspaces: [ws("a", full)], activeId: "a" }),
      { type: "addAgentPane", id: "a", pane: { id: "overflow", agentType: "claude", team: { roleId: null, teamId: "team-a", role: "overflow" } } },
    );
    expect(next.workspaces[0].panes).toHaveLength(17);
  });
});

describe("deckReducer pane naming", () => {
  it("renamePane sets the pane's manual name", () => {
    const next = deckReducer(
      state({ workspaces: [ws("a", ["a-1"])], activeId: "a" }),
      { type: "renamePane", wsId: "a", paneId: "a-1", name: "Build" },
    );
    expect(next.workspaces[0].panes[0]).toEqual({ id: "a-1", agentType: "claude", team: { roleId: null, teamId: "team-a", role: "a-1" }, name: "Build" });
  });

  it("setPaneAutoTitle sets the auto title", () => {
    const next = deckReducer(
      state({ workspaces: [ws("a", ["a-1"])], activeId: "a" }),
      { type: "setPaneAutoTitle", wsId: "a", paneId: "a-1", title: "~/x" },
    );
    expect(next.workspaces[0].panes[0]).toEqual({ id: "a-1", agentType: "claude", team: { roleId: null, teamId: "team-a", role: "a-1" }, autoTitle: "~/x" });
  });

  it("setPaneAutoTitle returns the SAME state when the title is unchanged", () => {
    const start = state({
      workspaces: [
        {
          id: "a",
          instance: createWorkspaceInstance(),
          name: "a",
          folders: [{ id: "root", path: "/tmp" }],
          worktreeBaseDir: null,
          teams: [team("team-a")],
          panes: [{ id: "a-1", agentType: "claude", team: { roleId: null, teamId: "team-a", role: "a-1" }, autoTitle: "same" }],
        },
      ],
      activeId: "a",
    });
    const next = deckReducer(start, {
      type: "setPaneAutoTitle",
      wsId: "a",
      paneId: "a-1",
      title: "same",
    });
    expect(next).toBe(start); // no change → same ref → no re-render
  });
});

describe("deckReducer toggleMinimize", () => {
  it("minimizes a pane into the minimized set", () => {
    const next = deckReducer(
      state({
        workspaces: [ws("a", ["a-1", "a-2", "a-3"])],
        activeId: "a",
        viewByWs: { a: { select: "a-1" } },
      }),
      { type: "toggleMinimize", wsId: "a", paneId: "a-2" },
    );
    expect(next.viewByWs).toEqual({ a: { select: "a-1", minimized: ["a-2"] } });
  });

  it("restores a minimized pane by taking it off the set, the selection where it was", () => {
    const next = deckReducer(
      state({
        workspaces: [ws("a", ["a-1", "a-2", "a-3"])],
        activeId: "a",
        viewByWs: { a: { select: "a-1", minimized: ["a-2", "a-3"] } },
      }),
      { type: "toggleMinimize", wsId: "a", paneId: "a-2" },
    );
    // a-2 leaves the set; a-3 stays minimized. Selecting it is the "back"
    // of presentation's, when it takes the keyboard.
    expect(next.viewByWs).toEqual({ a: { select: "a-1", minimized: ["a-3"] } });
  });

  it("prunes the whole view when the last minimized pane is restored", () => {
    const next = deckReducer(
      state({
        workspaces: [ws("a", ["a-1", "a-2"])],
        activeId: "a",
        viewByWs: { a: { minimized: ["a-2"] } },
      }),
      { type: "toggleMinimize", wsId: "a", paneId: "a-2" },
    );
    // minimized empties → undefined, and nothing else is left in the view.
    expect(next.viewByWs).toEqual({});
  });

  it("drops a maximize when the maximized pane is itself minimized", () => {
    const next = deckReducer(
      state({
        workspaces: [tws("a", ["a-1", "a-2"])],
        activeId: "a",
        viewByWs: { a: open({ focus: ["a-1"] }) },
      }),
      { type: "toggleMinimize", wsId: "a", paneId: "a-1" },
    );
    // You can't spotlight a hidden pane: focus is cleared, a-1 is minimized.
    expect(next.viewByWs).toEqual({ a: open({ minimized: ["a-1"] }) });
  });

  it("keeps a maximize when a DIFFERENT pane is minimized", () => {
    const next = deckReducer(
      state({
        workspaces: [ws("a", ["a-1", "a-2", "a-3"])],
        activeId: "a",
        viewByWs: { a: { focus: ["a-1"], select: "a-1" } },
      }),
      { type: "toggleMinimize", wsId: "a", paneId: "a-2" },
    );
    expect(next.viewByWs).toEqual({
      a: { focus: ["a-1"], select: "a-1", minimized: ["a-2"] },
    });
  });

  it("restore leaves a maximize on ANOTHER pane as it is", () => {
    // Minimize C, maximize A, restore C: the maximize ends in the "back" of
    // presentation's (`stage/unhide.ts`), not in the list's write.
    const next = deckReducer(
      state({
        workspaces: [tws("a", ["a-1", "a-2", "a-3"])],
        activeId: "a",
        viewByWs: { a: { focus: ["a-1"], select: "a-1", minimized: ["a-3"] } },
      }),
      { type: "toggleMinimize", wsId: "a", paneId: "a-3" },
    );
    expect(next.viewByWs).toEqual({ a: { focus: ["a-1"], select: "a-1" } });
  });

  it("closeAgent drops the closed pane from the minimized set", () => {
    const next = deckReducer(
      state({
        workspaces: [tws("a", ["a-1", "a-2", "a-3"])],
        activeId: "a",
        viewByWs: { a: open({ select: "a-1", minimized: ["a-2", "a-3"] }) },
      }),
      { type: "closeAgent", wsId: "a", paneId: "a-2", at: "2026-01-01T00:00:00.000Z" },
    );
    expect(next.workspaces[0].panes.map((p) => p.id)).toEqual(["a-1", "a-3"]);
    expect(next.viewByWs).toEqual({ a: open({ select: "a-1", minimized: ["a-3"] }) });
  });
});

describe("deckReducer archive and restore", () => {
  const AT = "2026-11-16T10:00:00.000Z";
  const archivedWs = (id: string): Workspace => ({ ...ws(id, [`${id}-1`]), archived: { at: AT, phase: "archived" } });

  it("archiving the open workspace moves the person to the first visible one and keeps its view", () => {
    const next = deckReducer(
      state({
        workspaces: [ws("a", ["a-1"]), ws("b", ["b-1"])],
        activeId: "a",
        viewByWs: { a: { focus: ["a-1"], select: "a-1" } },
      }),
      { type: "archiveWorkspace", id: "a", at: AT, panes: ["a-1"] },
    );
    expect(next.workspaces[0].archived).toEqual({ at: AT, phase: "archiving" });
    expect(next.activeId).toBe("b");
    // Kept whole for restore — archive is not close.
    expect(next.viewByWs.a).toEqual({ focus: ["a-1"], select: "a-1" });
  });

  it("archiving the last visible workspace leaves nobody active", () => {
    const next = deckReducer(
      state({ workspaces: [archivedWs("a"), ws("b", ["b-1"])], activeId: "b" }),
      { type: "archiveWorkspace", id: "b", at: AT, panes: ["b-1"] },
    );
    expect(next.activeId).toBe("");
  });

  it("archiving an already archived workspace returns the same state", () => {
    const before = state({ workspaces: [archivedWs("a"), ws("b", [])], activeId: "b" });
    expect(deckReducer(before, { type: "archiveWorkspace", id: "a", at: AT, panes: [] })).toBe(before);
  });

  it("refuses to select an archived workspace", () => {
    const before = state({ workspaces: [archivedWs("a"), ws("b", [])], activeId: "b" });
    expect(deckReducer(before, { type: "selectWorkspace", id: "a" })).toBe(before);
  });

  it("restores into view, where it was in the order", () => {
    const next = deckReducer(
      state({ workspaces: [archivedWs("a"), ws("b", ["b-1"])], activeId: "b" }),
      { type: "restoreWorkspace", id: "a" },
    );
    expect(next.workspaces.map((w) => [w.id, w.archived])).toEqual([
      ["a", undefined],
      ["b", undefined],
    ]);
    expect(next.activeId).toBe("a");
  });

  it("closing the open workspace never falls back onto an archived one", () => {
    const next = deckReducer(
      state({ workspaces: [archivedWs("a"), ws("b", []), ws("c", [])], activeId: "b" }),
      { type: "closeWorkspace", id: "b", at: AT },
    );
    expect(next.activeId).toBe("c");
  });

  it("settles the archive with what it still owes", () => {
    const next = deckReducer(
      state({ workspaces: [{ ...ws("a", ["a-1"]), archived: { at: AT, phase: "archiving" } }], activeId: "" }),
      { type: "settleArchive", id: "a", warnings: { reaps: ["a-1"], disarm: false } },
    );
    expect(next.workspaces[0].archived).toEqual({ at: AT, phase: "archived", warnings: { reaps: ["a-1"], disarm: false } });
  });
});
