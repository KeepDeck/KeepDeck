import { describe, expect, it } from "vitest";
import type { ResumeBlock } from "./sessionResumeView";
import type { SessionPickRow } from "../domain/agents";
import type { Pane, Workspace } from "../domain/deck";
import type { SessionRecord } from "../domain/journal";
import { createWorkspaceInstance } from "../domain/workspaceInstance";
import { recordedYolo, resumeDropsYolo, sessionPickItems, sessionYolo, sessionPickKey } from "./sessionPickView";

const NOW = 1_000_000;
const row = (sessionId: string, extra: Partial<SessionPickRow["handle"]> = {}): SessionPickRow => ({
  handle: { agent: "claude", sessionId, cwd: "/repo/wt", title: `title ${sessionId}`, ...extra },
  mtime: NOW,
});
const facts = (over: Partial<Parameters<typeof sessionPickItems>[1]> = {}) => ({
  loadingMore: false,
  blockOf: null,
  pickedId: null,
  now: NOW,
  ...over,
});

const record = (sessionId: string, yolo?: boolean, agent = "claude"): SessionRecord => ({
  agent,
  sessionId,
  cwd: "/repo",
  boundAt: "2026-07-19T10:00:00.000Z",
  ...(yolo !== undefined && { yolo }),
  state: "closed",
  endedAt: "2026-07-19T11:00:00.000Z",
});
// Two clients of one history, as their manifests declare them.
const storeId = (agent: string) => (agent === "opencode-native" ? "opencode" : agent);

describe("sessionYolo", () => {
  it("answers for a held session by the pane holding it, whatever the journal says, and by the journal for the rest", () => {
    const pane = (id: string, sessionId: string, agentType = "claude"): Pane => ({
      id,
      agentType,
      team: { roleId: null, teamId: "team-1", role: id },
      session: { id: sessionId, boundAt: "2026-07-19T10:00:00.000Z" },
    });
    const elsewhere: Workspace = {
      id: "away",
      instance: createWorkspaceInstance(),
      name: "away",
      folders: [{ id: "root", path: "/repo" }],
      worktreeBaseDir: null,
      panes: [pane("left", "left-yolo"), pane("entered", "entered-yolo"), pane("native", "shared", "opencode-native")],
    };
    const journal = { home: [record("left-yolo", true), record("entered-yolo"), record("closed", true)] };
    const runs = new Set(["entered", "native"]);
    const asked = sessionYolo({ workspaces: [elsewhere], journal }, "home", storeId, ({ id }) => runs.has(id));
    expect(asked({ agent: "claude", sessionId: "left-yolo" })).toBe(false);
    expect(asked({ agent: "claude", sessionId: "entered-yolo" })).toBe(true);
    expect(asked({ agent: "opencode", sessionId: "shared" })).toBe(true);
    expect(asked({ agent: "codex", sessionId: "entered-yolo" })).toBeUndefined();
    expect(asked({ agent: "claude", sessionId: "closed" })).toBe(true);
  });
});

describe("resumeDropsYolo", () => {
  it("is so only for a row that does not say YOLO of a session the journal knows ran in it", () => {
    const journal = {
      away: [record("away", true), record("mixed", true), record("native", true, "opencode-native")],
      far: [record("mixed")],
      home: [record("on", true), record("off")],
    };
    const drops = (sessionId: string, over: { agent?: string; yolo?: boolean } = {}) =>
      resumeDropsYolo({ agent: "claude", sessionId, cwd: "/repo", ...over }, journal, "home", storeId);
    expect(drops("on")).toBe(true);
    expect(drops("away")).toBe(true);
    expect(drops("native", { agent: "opencode" })).toBe(true);
    // The journal's own row carries it: nothing is dropped.
    expect(drops("on", { yolo: true })).toBe(false);
    for (const id of ["off", "mixed", "never"]) expect(drops(id)).toBe(false);
  });
});

describe("recordedYolo", () => {
  // `away` first: home answering first must be the rule, not key order.
  const ran = recordedYolo(
    {
      away: [record("away", true), record("both", true), record("on-off", true), record("off-on"), record("agreed", true), record("shared", true, "opencode-native")],
      far: [record("on-off"), record("off-on", true), record("agreed", true)],
      home: [record("on", true), record("off"), record("both"), record("shared-home", true, "opencode")],
    },
    "home",
    storeId,
  );
  const asked = (sessionId: string, agent = "claude") => ran({ agent, sessionId });

  it("answers how a session ran, absent meaning without — the home workspace first, then any other", () => {
    expect(asked("on")).toBe(true);
    expect(asked("off")).toBe(false);
    expect(asked("away")).toBe(true);
    expect(asked("both")).toBe(false);
  });

  it("says on for a session other workspaces recorded only when they all ran it so, in either order", () => {
    expect(asked("agreed")).toBe(true);
    expect(asked("on-off")).toBe(false);
    expect(asked("off-on")).toBe(false);
  });

  it("knows a session by its store: another client of the same history, not another agent with the same id", () => {
    expect(asked("shared", "opencode")).toBe(true);
    expect(asked("shared-home", "opencode-native")).toBe(true);
    expect(asked("on", "codex")).toBeUndefined();
    expect(asked("shared")).toBeUndefined();
    expect(asked("never")).toBeUndefined();
  });
});

describe("sessionPickItems — the Start-from picker's list", () => {
  it("lists each session under its row key, named by its title or, failing that, its id", () => {
    const items = sessionPickItems([row("a"), row("b", { title: undefined })], facts());
    expect(items.map(sessionPickKey)).toEqual(["claude:a", "claude:b"]);
    expect(items.map((i) => (i.kind === "session" ? i.name : i.kind))).toEqual(["title a", "b"]);
  });

  it("says where and how old in the meta line, and a held-back resume's reason after it", () => {
    const [plain] = sessionPickItems([row("a")], facts());
    expect(plain.kind === "session" && plain.meta).toMatch(/^wt · /);
    const [noDir] = sessionPickItems([row("a", { cwd: "" })], facts());
    expect(noDir.kind === "session" && noDir.meta).toMatch(/^no directory · /);
    const [gone] = sessionPickItems([row("a")], facts({ blockOf: () => "dir-gone" }));
    expect(gone.kind === "session" && gone.meta).toMatch(/ · directory is gone — fork instead$/);
  });

  it("dims a held-back row, and an outside-held one as busy; offers forks without a gate", () => {
    const blocks: Record<string, ResumeBlock> = { a: null, b: "claimed", c: "busy-outside" };
    const items = sessionPickItems(
      [row("a"), row("b"), row("c")],
      facts({ blockOf: (r) => blocks[r.handle.sessionId] }),
    );
    expect(items.map((i) => i.kind === "session" && [i.blocked, i.busy])).toEqual([
      [false, false],
      [true, false],
      [true, true],
    ]);
    const forks = sessionPickItems([row("b")], facts({ blockOf: null }));
    expect(forks[0].kind === "session" && forks[0].blocked).toBe(false);
  });

  it("draws a seam under every row something follows — the last only while a page loads under it", () => {
    const rows = [row("a"), row("b")];
    const seams = (loadingMore: boolean) =>
      sessionPickItems(rows, facts({ loadingMore })).flatMap((i) => (i.kind === "session" ? [i.seam] : []));
    expect(seams(false)).toEqual([true, false]);
    expect(seams(true)).toEqual([true, true]);
  });

  it("marks the picked row only", () => {
    const items = sessionPickItems([row("a"), row("b")], facts({ pickedId: "b" }));
    expect(items.map((i) => i.kind === "session" && i.active)).toEqual([false, true]);
  });

  it("ends in the loading tail while a page rides, or in the empty line when nothing matched", () => {
    expect(sessionPickItems([row("a")], facts({ loadingMore: true })).map((i) => i.kind)).toEqual([
      "session",
      "more",
    ]);
    expect(sessionPickItems([], facts({ loadingMore: true })).map((i) => i.kind)).toEqual(["more"]);
    expect(sessionPickItems([], facts()).map((i) => i.kind)).toEqual(["empty"]);
    expect(sessionPickItems([], facts({ loadingMore: true }))[0]).toMatchObject({ label: "Loading more sessions" });
    expect(sessionPickItems([], facts())[0]).toMatchObject({ text: "No sessions match" });
    expect(sessionPickItems([row("a")], facts()).map((i) => i.kind)).toEqual(["session"]);
  });
});
