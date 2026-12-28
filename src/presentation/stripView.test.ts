import { describe, expect, it, vi } from "vitest";
import { team, teamedWorkspace, workspace } from "../domain/deck/reducer.testSupport";
import type { Workspace } from "../domain/deck";
import type { AgentMark, MarkOf } from "./agentMark";
import { stripView } from "./stripView";

const ONE_TEAM_OF_THREE = teamedWorkspace("ws-a", ["pane-1", "pane-2", "pane-3"]);

const THREE_TEAMS_OF_ONE: Workspace = {
  ...workspace("ws-b", []),
  teams: [team("team-1"), team("team-2"), team("team-3")],
  panes: [
    { id: "pane-4", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "lead" } },
    { id: "pane-5", agentType: "claude", team: { roleId: null, teamId: "team-2", role: "lead" } },
    { id: "pane-6", agentType: "claude", team: { roleId: null, teamId: "team-3", role: "lead" } },
  ],
};

/** The agents' marks: those named, the rest up and free. */
const frames =
  (entries: Record<string, AgentMark>): MarkOf =>
  (paneId) =>
    entries[paneId] ?? "idle";

/** A workspace holding one team whose worktree is mid-create, or failed. */
const creatingTeam = (error?: string): Workspace => ({
  ...workspace("ws-c", []),
  teams: [
    {
      id: "team-1",
      name: "team-1",
      location: { kind: "provisioning", intent: { repo: "/repo", path: "/wt", index: 1 }, error },
    },
  ],
});

describe("stripView marks", () => {
  it("carries every workspace the deck holds, in its order, the active one marked", () => {
    // Including one with nothing in it: the column is how a person reaches a
    // workspace, so a mark that disappears takes the way back with it.
    const { marks } = stripView(
      [THREE_TEAMS_OF_ONE, workspace("ws-empty", []), ONE_TEAM_OF_THREE],
      frames({}),
      "ws-a",
      {},
    );
    expect(marks.map((m) => [m.id, m.active])).toEqual([
      ["ws-b", false],
      ["ws-empty", false],
      ["ws-a", true],
    ]);
  });

  it("dots a mark with its workspace's loudest state, idle while quiet, stopped while none runs, none when empty", () => {
    // A mark is the only view into a workspace not on screen, so it says
    // whatever is loudest there — work in progress included.
    const view = (marks: Record<string, AgentMark>) =>
      stripView([THREE_TEAMS_OF_ONE], frames(marks), "", {}).marks[0];
    expect(view({}).dot).toBe("idle");
    expect(view({ "pane-4": "stopped", "pane-5": "stopped" }).dot).toBe("idle");
    expect(view({ "pane-4": "stopped", "pane-5": "stopped", "pane-6": "stopped" })).toMatchObject({
      dot: "stopped",
      label: "ws-b — no agent is running",
    });
    expect(view({ "pane-6": "done" }).dot).toBe("done");
    expect(view({ "pane-4": "working", "pane-6": "done" }).dot).toBe("working");
    expect(view({ "pane-4": "working", "pane-5": "waiting" }).dot).toBe("waiting");
    expect(view({ "pane-5": "waiting", "pane-6": "failed" })).toMatchObject({
      dot: "failed",
      label: "ws-b — something failed",
    });
    expect(stripView([workspace("ws-e", [])], frames({}), "", {}).marks[0].dot).toBeNull();
  });

  it("says a failed worktree create as loudly as a failed turn", () => {
    expect(stripView([creatingTeam("boom")], frames({}), "", {}).marks[0].dot).toBe("failed");
  });
});

describe("stripView active workspace", () => {
  it("names the one on screen and where its menu can move it, refusing past an end", () => {
    const deck = [ONE_TEAM_OF_THREE, THREE_TEAMS_OF_ONE, workspace("ws-e", [])];
    const at = (id: string) => stripView(deck, frames({}), id, {}).active;
    expect(at("ws-a")).toEqual({ id: "ws-a", name: "ws-a", moveUp: null, moveDown: { after: "ws-b" } });
    expect(at("ws-b")).toMatchObject({ moveUp: { before: "ws-a" }, moveDown: { after: "ws-e" } });
    expect(at("ws-e")).toMatchObject({ moveUp: { before: "ws-b" }, moveDown: null });
    expect(stripView([], frames({}), "", {}).active).toBeNull();
  });

  it("gives every mark its own places, for its right-click menu", () => {
    const deck = [ONE_TEAM_OF_THREE, THREE_TEAMS_OF_ONE, workspace("ws-e", [])];
    const { marks } = stripView(deck, frames({}), "ws-a", {});
    expect(marks.map((mark) => [mark.id, mark.moveUp, mark.moveDown])).toEqual([
      ["ws-a", null, { after: "ws-b" }],
      ["ws-b", { before: "ws-a" }, { after: "ws-e" }],
      ["ws-e", { before: "ws-b" }, null],
    ]);
  });

  it("uses each visible position without searching the order for that workspace again", () => {
    const deck = Array.from({ length: 128 }, (_, i) => workspace(`row-${i}`, []));
    const searches = vi.spyOn(Array.prototype, "indexOf");
    try {
      const { marks } = stripView(deck, frames({}), "row-64", {});
      const lookups = searches.mock.calls.filter(([id]) => typeof id === "string" && id.startsWith("row-"));
      expect(lookups).toHaveLength(0);
      expect(marks[64]).toMatchObject({ moveUp: { before: "row-63" }, moveDown: { after: "row-65" } });
    } finally {
      searches.mockRestore();
    }
  });

  it("draws no mark for an archived workspace, and moves among the marks there are", () => {
    const put = (ws: Workspace): Workspace => ({ ...ws, archived: { at: "2026-11-16T00:00:00.000Z", phase: "archived" } });
    const deck = [workspace("ws-a", []), put(workspace("ws-x", [])), workspace("ws-b", []), put(workspace("ws-y", []))];
    const view = stripView(deck, frames({}), "ws-b", {});
    expect(view.marks.map((mark) => mark.id)).toEqual(["ws-a", "ws-b"]);
    // ...and counts them, for the door at the strip's foot.
    expect(view.archivedDoor).toEqual({ count: "2", label: "2 archived workspaces — open the Workspaces window" });
    // Up from ws-b lands before ws-a — past the archived row between them,
    // which keeps its place in the deck's order.
    expect(view.active).toMatchObject({ moveUp: { before: "ws-a" }, moveDown: null });
    // Every workspace archived: no marks, nobody on screen — and the door,
    // the one way back to them, said for one.
    expect(stripView([put(workspace("ws-a", []))], frames({}), "", {})).toEqual({
      marks: [],
      active: null,
      archivedDoor: { count: "1", label: "1 archived workspace — open the Workspaces window" },
    });
  });

  it("caps the door's badge as every corner count is, while its label says how many", () => {
    const deck = Array.from({ length: 100 }, (_, i): Workspace => ({
      ...workspace(`ws-${i}`, []),
      archived: { at: "2026-11-16T00:00:00.000Z", phase: "archived" },
    }));
    expect(stripView(deck, frames({}), "", {}).archivedDoor).toEqual({
      count: "99+",
      label: "100 archived workspaces — open the Workspaces window",
    });
  });

  it("opens no door to the archive while nothing is archived", () => {
    expect(stripView([ONE_TEAM_OF_THREE, workspace("ws-e", [])], frames({}), "ws-a", {}).archivedDoor).toBeNull();
    expect(stripView([], frames({}), "", {}).archivedDoor).toBeNull();
  });
});

describe("a mark's letters", () => {
  it("are the deck's one pass: two workspaces of one name never share a mark", () => {
    const marks = stripView([{ ...workspace("a", []), name: "KeepDeck" }, { ...workspace("b", []), name: "KeepDeck Web" }], frames({}), "a", {}).marks;
    expect(marks.map((mark) => mark.initials)).toEqual(["KD", "KW"]);
  });

  it("are the person's own when they chose them", () => {
    const marks = stripView([{ ...workspace("a", []), name: "KeepDeck", mark: "★" }], frames({}), "a", {}).marks;
    expect(marks[0].initials).toBe("★");
  });
});

describe("a mark's teams, for the slid-open strip", () => {
  it("lists each team in deck order with its own dot, the open one marked", () => {
    const { teams } = stripView(
      [THREE_TEAMS_OF_ONE],
      frames({ "pane-4": "working", "pane-5": "waiting" }),
      "ws-b",
      { "ws-b": { teamOpen: "team-2" } },
    ).marks[0];
    expect(teams.map((t) => [t.id, t.dot, t.open])).toEqual([
      ["team-1", "working", false],
      ["team-2", "waiting", true],
      ["team-3", "idle", false],
    ]);
    expect(teams[1].label).toBe("team-2 — Waiting for you");
  });

  it("folds the mark's dot from the very dots the rows wear", () => {
    // One pass, not two: a row and its mark can never rank a team apart.
    const mark = stripView(
      [THREE_TEAMS_OF_ONE],
      frames({ "pane-4": "done", "pane-6": "failed" }),
      "",
      {},
    ).marks[0];
    expect(mark.teams.map((t) => t.dot)).toEqual(["done", "idle", "failed"]);
    expect(mark.dot).toBe("failed");
  });

  it("keeps a creating team's dot unreduced, where the mark has it as starting", () => {
    const mark = stripView([creatingTeam()], frames({}), "", {}).marks[0];
    expect(mark.teams[0].dot).toBe("creating");
    expect(mark.dot).toBe("starting");
  });

  it("marks nothing open at the cards level, or for a team the workspace lost", () => {
    const open = (teamOpen?: string) =>
      stripView([THREE_TEAMS_OF_ONE], frames({}), "", { "ws-b": { teamOpen } }).marks[0].teams.some(
        (t) => t.open,
      );
    expect(open(undefined)).toBe(false);
    expect(open("team-gone")).toBe(false);
    expect(open("team-3")).toBe(true);
  });

  it("has no teams to list for a workspace without any", () => {
    const empty: Workspace = { ...workspace("ws-e", []), teams: [] };
    expect(stripView([empty], frames({}), "", {}).marks[0].teams).toEqual([]);
  });
});
