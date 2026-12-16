import { describe, expect, it } from "vitest";
import {
  DECK_MIN_READER,
  DECK_OLDEST_READ,
  DECK_ROLE_READER,
  DECK_STATE_VERSION,
  migrateDeck,
  migrateSettings,
  settingsFloorBreach,
  SETTINGS_VERSION,
} from "./migrations";

describe("migrateDeck — revision ladder + compatibility floor", () => {
  it("the deck + settings revisions are the expected values", () => {
    // Pin the bumps so a forgotten version bump (the r3 SETTINGS miss) fails
    // loudly rather than silently shrinking the ladder-loop's coverage.
    expect(DECK_STATE_VERSION).toBe(16);
    expect(DECK_OLDEST_READ).toBe(11);
    expect(SETTINGS_VERSION).toBe(29);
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
        version: 16,
        minVersion: 11,
        workspaces: [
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
        version: 16,
        minVersion: 11,
        workspaces: [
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
        version: 16,
        minVersion: 11,
        workspaces: [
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
    expect(out).toEqual({ kind: "ok", doc: { version: 16, minVersion: 11, workspaces } });
  });

  it("raises the deck floor to 15: an archive-unaware build must refuse the file, not run it", () => {
    // A v14 reader takes an archived workspace for one in use — opens it,
    // starts its agents — and saves the marker away. The floor is what it
    // checks first.
    expect(DECK_MIN_READER).toBe(15);
    const LAST_ARCHIVE_UNAWARE = 14;
    expect(DECK_MIN_READER).toBeGreaterThan(LAST_ARCHIVE_UNAWARE);
  });

  it("raises a deck's floor to 16 only for a place naming a role beside its address", () => {
    // A v15 reader takes such a place for the built-in role its address
    // spells, with that role's powers, and saves the role away; a deck with
    // no such place it reads right.
    const LAST_ROLE_UNAWARE = 15;
    expect(DECK_ROLE_READER).toBe(16);
    expect(DECK_ROLE_READER).toBeGreaterThan(LAST_ROLE_UNAWARE);
    expect(DECK_MIN_READER).toBeLessThanOrEqual(LAST_ROLE_UNAWARE);
  });

  it("v15 → v16 adds nothing to an older document", () => {
    const workspaces = [{ id: "ws-1", panes: [{ id: "p1", agentType: "claude", team: { teamId: "t", role: "lead" } }] }];
    expect(migrateDeck({ version: 15, minVersion: 15, workspaces })).toEqual({ kind: "ok", doc: { version: 16, minVersion: 15, workspaces } });
  });

  it("v14 → v15 adds nothing to an older document", () => {
    const workspaces = [{ id: "ws-1", name: "web", cwd: "/repo", worktreeBaseDir: null, panes: [] }];
    expect(migrateDeck({ version: 14, minVersion: 11, workspaces })).toEqual({
      kind: "ok",
      doc: { version: 16, minVersion: 11, workspaces },
    });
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
    const within = { ...above, newer: { version: DECK_STATE_VERSION + 21, minVersion: DECK_ROLE_READER } };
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
    expect(DECK_ROLE_READER).toBeLessThanOrEqual(DECK_STATE_VERSION);
  });
});

describe("migrateSettings", () => {
  it("consumes a stored scrollback from a pre-29 or unstamped document", () => {
    expect(migrateSettings({ version: 28, scrollback: 10_000, dockMode: "floating" })).toEqual({
      version: 28,
      dockMode: "floating",
    });
    expect(migrateSettings({ scrollback: 200_000 })).toEqual({});
    expect(migrateSettings({ version: 1 })).toEqual({ version: 1 });
  });

  it("keeps a scrollback written at revision 29 — pinned, not tied to the current version — or newer", () => {
    expect(migrateSettings({ version: 29, scrollback: 10_000 })).toEqual({
      version: 29,
      scrollback: 10_000,
    });
    expect(migrateSettings({ version: 30, scrollback: 200_000 })).toEqual({
      version: 30,
      scrollback: 200_000,
    });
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
