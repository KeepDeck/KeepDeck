import { describe, expect, it } from "vitest";
import {
  DECK_MIN_READER,
  DECK_OLDEST_READ,
  DECK_STATE_VERSION,
  migrateDeck,
  settingsFloorBreach,
  SETTINGS_VERSION,
} from "./migrations";

describe("migrateDeck — revision ladder + compatibility floor", () => {
  it("the deck + settings revisions are the expected values", () => {
    // Pin the bumps so a forgotten version bump (the r3 SETTINGS miss) fails
    // loudly rather than silently shrinking the ladder-loop's coverage.
    expect(DECK_STATE_VERSION).toBe(21);
    expect(DECK_OLDEST_READ).toBe(11);
    expect(SETTINGS_VERSION).toBe(32);
  });

  it("upgrades the oldest document it reads hop by hop to the current revision", () => {
    const out = migrateDeck({ version: DECK_OLDEST_READ, minVersion: 11, workspaces: [], marker: "kept" });
    expect(out.kind).toBe("ok");
    if (out.kind !== "ok") return;
    expect(out.doc.version).toBe(DECK_STATE_VERSION);
    expect(out.doc.marker).toBe("kept"); // steps transform, never truncate
  });

  it("the ladder has no holes: every revision it reads reaches the current one", () => {
    for (let v = DECK_OLDEST_READ; v <= DECK_STATE_VERSION; v++) {
      const out = migrateDeck({ version: v, minVersion: 11 });
      expect(out.kind, `v${v}`).toBe("ok");
      if (out.kind === "ok") expect(out.doc.version).toBe(DECK_STATE_VERSION);
    }
  });

  it("turns away every document older than the oldest revision it reads — with its floor or without", () => {
    // Every deck since 0.22.0 is v11 or later; an older one is set aside
    // and the person told, not climbed.
    for (let v = 1; v < DECK_OLDEST_READ; v++) {
      expect(migrateDeck({ version: v }), `v${v}`).toEqual({ kind: "tooOld", version: v });
      expect(migrateDeck({ version: v, minVersion: 1, workspaces: [] }), `v${v} floored`).toEqual({ kind: "tooOld", version: v });
    }
  });

  it("v11 → v12 moves each workspace's entries of the top-level view maps into its view, and deletes the maps", () => {
    const out = migrateDeck({
      version: 11,
      minVersion: 11,
      focusByWs: { "ws-1": "pane-1" },
      selectByWs: { "ws-1": "pane-2", "ws-gone": "pane-9" },
      teamOpenByWs: { "ws-2": "team-2" },
      workspaces: [
        { id: "ws-1", panes: [] },
        { id: "ws-2", panes: [] },
        { id: "ws-3", panes: [] },
        "not a workspace",
      ],
    });
    expect(out).toEqual({
      kind: "ok",
      doc: {
        version: DECK_STATE_VERSION,
        minVersion: 11,
        projects: [
          { id: "ws-1", view: { focus: ["pane-1"], select: "pane-2" }, panes: [] },
          { id: "ws-2", view: { teamOpen: "team-2" }, panes: [] },
          { id: "ws-3", panes: [] },
          "not a workspace",
        ],
      },
    });
  });

  it("v12 → v13 turns a workspace's one focus into the list of spotlights, and leaves every other view alone", () => {
    const out = migrateDeck({
      version: 12,
      minVersion: 11,
      workspaces: [
        { id: "ws-1", view: { focus: "pane-1", select: "pane-2" } },
        { id: "ws-2", view: { select: "pane-3" } },
        { id: "ws-3", view: { focus: 7 } },
        { id: "ws-4" },
        "not a workspace",
      ],
    });
    expect(out).toEqual({
      kind: "ok",
      doc: {
        version: DECK_STATE_VERSION,
        minVersion: 11,
        projects: [
          { id: "ws-1", view: { focus: ["pane-1"], select: "pane-2" } },
          { id: "ws-2", view: { select: "pane-3" } },
          { id: "ws-3", view: { focus: 7 } },
          { id: "ws-4" },
          "not a workspace",
        ],
      },
    });
  });

  it("v13 → v14 names the agent of every pane written without one, and only those", () => {
    // Before v14 an absent agentType MEANT claude — the one agent there was
    // when panes started naming theirs. The file now says so itself, and a
    // pane naming any agent keeps it, a retired one included.
    const out = migrateDeck({
      version: 13,
      minVersion: 11,
      workspaces: [
        {
          id: "ws-1",
          panes: [
            { id: "p1" },
            { id: "p2", agentType: "codex" },
            { id: "p3", agentType: "retired" },
            "not a pane",
          ],
        },
        { id: "ws-2" },
        "not a workspace",
      ],
    });
    expect(out).toEqual({
      kind: "ok",
      doc: {
        version: DECK_STATE_VERSION,
        minVersion: 11,
        projects: [
          {
            id: "ws-1",
            panes: [
              { id: "p1", agentType: "claude" },
              { id: "p2", agentType: "codex" },
              { id: "p3", agentType: "retired" },
              "not a pane",
            ],
          },
          { id: "ws-2" },
          "not a workspace",
        ],
      },
    });
  });

  it("v13 → v14 leaves an already-named deck exactly as it was", () => {
    const workspaces = [{ id: "ws-1", panes: [{ id: "p1", agentType: "kimi" }] }];
    const out = migrateDeck({ version: 13, minVersion: 11, workspaces });
    expect(out).toEqual({ kind: "ok", doc: { version: DECK_STATE_VERSION, minVersion: 11, projects: workspaces } });
  });

  it("reads a v16 deck while excluding readers that would start its saved agents", () => {
    const workspaces = [{ id: "ws-1", panes: [{ id: "p1", idle: { reason: "suspended", at: "before" } }] }];
    expect(migrateDeck({ version: 16, minVersion: 15, workspaces })).toEqual({
      kind: "ok",
      doc: { version: DECK_STATE_VERSION, minVersion: 15, projects: workspaces },
    });
    expect(DECK_MIN_READER).toBeGreaterThan(16);
  });

  it("v15 → v16 adds nothing to an older document", () => {
    const workspaces = [{ id: "ws-1", panes: [{ id: "p1", agentType: "claude", team: { teamId: "t", role: "lead" } }] }];
    expect(migrateDeck({ version: 15, minVersion: 15, workspaces })).toEqual({ kind: "ok", doc: { version: DECK_STATE_VERSION, minVersion: 15, projects: workspaces } });
  });

  it("v14 → v15 adds nothing to an older document", () => {
    const workspaces = [{ id: "ws-1", name: "web", worktreeBaseDir: null, panes: [] }];
    expect(migrateDeck({ version: 14, minVersion: 11, workspaces })).toEqual({
      kind: "ok",
      doc: { version: DECK_STATE_VERSION, minVersion: 11, projects: workspaces },
    });
  });

  it("v18 → v19 makes the one directory a project had its one folder", () => {
    const ws = { id: "ws-1", name: "web", worktreeBaseDir: null, panes: [] };
    const out = migrateDeck({ version: 18, minVersion: 17, workspaces: [{ ...ws, cwd: "/repo" }, { ...ws, cwd: " " }] });
    expect(out.kind === "ok" && out.doc.projects).toEqual([
      { ...ws, folders: [{ id: "root", path: "/repo" }] },
      { ...ws, folders: [] },
    ]);
  });

  it("v19 → v20 keeps each team's directory, and turns how it was chosen into evidence", () => {
    const folders = [{ id: "a", path: "/a" }, { id: "b", path: "/b" }];
    const registration = { checkout: "1:3", admin: "1:4" };
    const team = { id: "t", name: "t", cwd: "/wt/b", branch: "kd/b" };
    const out = migrateDeck({
      version: 19,
      minVersion: 19,
      workspaces: [{
        id: "ws-1", cwd: "/a", folders,
        teams: [
          { ...team, cwd: "/b", target: { kind: "main", folderId: "b" } },
          { ...team, target: { kind: "linked", folderId: "b", path: "/wt/b", registration } },
          { ...team, target: { kind: "legacy" } },
        ],
      }],
    });
    expect(out.kind === "ok" && out.doc.projects).toEqual([{
      id: "ws-1", folders,
      teams: [
        { ...team, cwd: "/b", source: { folderId: "b" } },
        { ...team, source: { folderId: "b", registration } },
        { ...team, source: null },
      ],
    }]);
  });

  it("reads a NEWER revision as-is when its floor admits this build", () => {
    // The forward-compat contract: an additive future is not our problem —
    // the tolerant reader + extras preservation take it from here.
    const doc = { version: DECK_STATE_VERSION + 5, minVersion: 1, future: true };
    const out = migrateDeck(doc);
    expect(out).toEqual({ kind: "ok", doc });
  });

  it("parks a file whose kept floor is above this build, though the floor it declares admits it", () => {
    // One floor for reading and for writing back: read under the declared
    // one, this build would write the kept one above itself and park on its
    // own file at the next launch.
    const above = { version: DECK_STATE_VERSION + 1, minVersion: DECK_MIN_READER, newer: { version: DECK_STATE_VERSION + 21, minVersion: DECK_STATE_VERSION + 1 } };
    expect(migrateDeck(above)).toEqual({ kind: "incompatible", version: DECK_STATE_VERSION + 1, minVersion: DECK_STATE_VERSION + 1 });
    const within = { ...above, newer: { version: DECK_STATE_VERSION + 21, minVersion: DECK_MIN_READER } };
    expect(migrateDeck(within).kind).toBe("ok");
  });

  it("parks a file whose floor is above this build — whatever revision it names", () => {
    expect(
      migrateDeck({ version: 9, minVersion: DECK_STATE_VERSION + 1 }),
    ).toEqual({ kind: "incompatible", version: 9, minVersion: DECK_STATE_VERSION + 1 });
  });

  it("a newer file WITHOUT a declared floor can only promise itself — parked", () => {
    // Pre-floor writers never emitted minVersion; a future build that
    // stopped writing it gets the conservative treatment.
    const out = migrateDeck({ version: DECK_STATE_VERSION + 1 });
    expect(out.kind).toBe("incompatible");
  });

  it("rejects a revision no build ever wrote and a non-numeric version", () => {
    expect(migrateDeck({ version: 0 }).kind).toBe("unusable");
    expect(migrateDeck({ version: 11.5, minVersion: 11 }).kind).toBe("unusable");
    expect(migrateDeck({ version: "1" }).kind).toBe("unusable");
    expect(migrateDeck({}).kind).toBe("unusable");
  });

  it("this build writes a floor no higher than itself", () => {
    // A floor above the writer's own revision would park the writer's own
    // files — a nonsense state the constants must never reach.
    expect(DECK_MIN_READER).toBeLessThanOrEqual(DECK_STATE_VERSION);
  });
});

describe("settingsFloorBreach", () => {
  it("admits anything at or below this build, and unmarked documents", () => {
    expect(settingsFloorBreach({ version: 1 })).toBeNull();
    expect(settingsFloorBreach({ version: 99, minVersion: 1 })).toBeNull();
    expect(settingsFloorBreach({})).toBeNull(); // hand-made file, no markers
  });

  it("admits a bare high version with no declared floor (reads tolerantly)", () => {
    // A hand-edited `version` bump must not nuke every setting to defaults —
    // only an explicit minVersion above this build shuts us out.
    expect(settingsFloorBreach({ version: 99, scrollback: 42 })).toBeNull();
  });

  it("reports a floor above this build", () => {
    expect(
      settingsFloorBreach({ version: 99, minVersion: SETTINGS_VERSION + 1 }),
    ).toBe(SETTINGS_VERSION + 1);
  });
});
