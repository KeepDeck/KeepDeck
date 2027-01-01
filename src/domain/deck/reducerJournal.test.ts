import { describe, expect, it } from "vitest";
import { createWorkspaceInstance } from "../workspaceInstance";
import { deckReducer, initialDeckState, type DeckState } from "./reducer";
import { deckState as state, workspace as ws } from "./reducer.testSupport";
import type { Workspace } from "./workspaces";

const AT = "2026-07-19T12:00:00.000Z";
const journalWorkspace = (): Workspace => ({
  id: "ws-1",
  instance: createWorkspaceInstance(),
  name: "ws-1",
  folders: [{ id: "root", path: "/repo" }],
  worktreeBaseDir: null,
  panes: [
    { id: "pane-1", agentType: "codex", team: { roleId: null, teamId: "team-r", role: "lead" }, name: "auth bug", yolo: true },
    { id: "pane-2", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "lead" } },
  ],
  teams: [
    { id: "team-1", name: "wt", location: { kind: "attached", cwd: "/repo/wt", branch: "kd/ws/2" } },
    { id: "team-r", name: "ws-1", location: { kind: "attached", cwd: "/repo" } },
  ],
});

const boundState = (): DeckState =>
  deckReducer(
    state({ workspaces: [journalWorkspace()], activeId: "ws-1" }),
    {
      type: "setPaneSession",
      wsId: "ws-1",
      paneId: "pane-1",
      session: { id: "s-1", boundAt: AT },
      transcriptPath: "/t/s-1.jsonl",
      at: AT,
    },
  );

const closedRecord = (sessionId: string) => ({
  agent: "claude" as const,
  sessionId,
  cwd: "/repo",
  boundAt: "2026-07-18T00:00:00.000Z",
  state: "closed" as const,
  endedAt: "2026-07-18T01:00:00.000Z",
});

describe("deckReducer journal", () => {
  it("records pane-derived fields when binding", () => {
    const bound = boundState();
    expect(bound.journal.records["ws-1"]).toEqual([
      {
        agent: "codex",
        sessionId: "s-1",
        cwd: "/repo",
        yolo: true,
        transcriptPath: "/t/s-1.jsonl",
        boundAt: AT,
        state: "live",
        paneId: "pane-1",
        teamId: "team-r",
        team: "ws-1",
      },
    ]);
    expect(bound.journal.tail).toHaveLength(1);
  });

  it("records the saved start and ignores late reports for an unresolved session", () => {
    const workspace = journalWorkspace();
    const [fixed, unknown] = workspace.panes;
    fixed.start = { kind: "fixed", cwd: "/old", branch: "before" };
    unknown.session = { id: "s-1", boundAt: AT };
    unknown.start = { kind: "unresolved", original: { agent: unknown.agentType, sessionId: "s-1", cwd: "/original" } };
    const before = state({ workspaces: [workspace], activeId: workspace.id });
    const report = { type: "setPaneSession", wsId: workspace.id, session: { id: "s-1", boundAt: AT }, at: AT } as const;
    const bound = deckReducer(before, { ...report, paneId: fixed.id });
    expect(bound.journal.records[workspace.id][0]).toMatchObject({ cwd: "/old", branch: "before" });
    expect(deckReducer(bound, { ...report, paneId: unknown.id })).toBe(bound);
  });

  it("keeps what the pane's own conversation runs on, and drops a word of another", () => {
    const bound = boundState();
    const word = { type: "conversationRan", paneId: "pane-1", sessionId: "s-1", choice: { id: "alpha", effort: "high" }, at: AT } as const;
    const told = deckReducer(bound, word);
    expect(told.journal.records["ws-1"][0].ran).toEqual({ choice: word.choice, at: AT });
    expect(deckReducer(told, { ...word, at: "later" })).toBe(told);
    expect(deckReducer(told, { ...word, choice: { id: "beta" }, at: "2026-07-19T11:59:59.000Z" })).toBe(told);
    for (const late of [{ ...word, sessionId: "s-0" }, { ...word, paneId: "pane-2" }, { ...word, paneId: "gone" }]) {
      expect(deckReducer(bound, late)).toBe(bound);
    }
  });

  it("keeps the other agent live when two panes report the same id and model", () => {
    const both = deckReducer(boundState(), {
      type: "setPaneSession", wsId: "ws-1", paneId: "pane-2",
      session: { id: "s-1", boundAt: AT }, at: AT,
    });
    const word = { type: "conversationRan", sessionId: "s-1", choice: { id: "alpha" }, at: AT } as const;
    const first = deckReducer(both, { ...word, paneId: "pane-1" });
    const second = deckReducer(first, { ...word, paneId: "pane-2" });
    const closed = deckReducer(second, {
      type: "closeAgent", wsId: "ws-1", paneId: "pane-2", at: AT, sealTitle: "review",
    });
    expect(closed.journal.records["ws-1"]).toMatchObject([
      { agent: "codex", teamId: "team-r", state: "live", cwd: "/repo", ran: { choice: word.choice } },
      { agent: "claude", teamId: "team-1", state: "closed", cwd: "/repo/wt", ran: { choice: word.choice }, title: "review" },
    ]);
  });

  it("uses a worktree pane's own cwd and branch", () => {
    const bound = deckReducer(
      state({ workspaces: [journalWorkspace()], activeId: "ws-1" }),
      {
        type: "setPaneSession",
        wsId: "ws-1",
        paneId: "pane-2",
        session: { id: "s-2", boundAt: AT },
        at: AT,
      },
    );
    expect(bound.journal.records["ws-1"][0]).toMatchObject({
      agent: "claude",
      cwd: "/repo/wt",
      branch: "kd/ws/2",
      team: "wt",
    });
  });

  it("seals the previous session on rebind, titled as the action says, and opens the next one", () => {
    const rebound = deckReducer(boundState(), {
      type: "setPaneSession",
      wsId: "ws-1",
      paneId: "pane-1",
      session: { id: "s-2", boundAt: AT },
      at: AT,
      // The dispatcher names it from the catalog the reducer cannot see.
      sealTitle: "auth bug",
    });
    const records = rebound.journal.records["ws-1"];
    expect(records.find((record) => record.sessionId === "s-1")).toMatchObject({
      state: "closed",
      endedAt: AT,
      title: "auth bug",
    });
    expect(records.find((record) => record.sessionId === "s-2")).toMatchObject({
      state: "live",
      paneId: "pane-1",
    });
    expect(rebound.journal.tail.map((event) => event.e)).toEqual([
      "bound",
      "sealed",
      "bound",
    ]);
  });

  it("seals a journal row when its binding is cleared", () => {
    const cleared = deckReducer(boundState(), {
      type: "setPaneSession",
      wsId: "ws-1",
      paneId: "pane-1",
      session: null,
      at: AT,
    });
    expect(cleared.journal.records["ws-1"][0]).toMatchObject({
      state: "closed",
      endedAt: AT,
    });
  });

  it("seals a bound row on agent close and ignores a never-bound pane", () => {
    const closed = deckReducer(boundState(), {
      type: "closeAgent",
      wsId: "ws-1",
      paneId: "pane-1",
      at: AT,
      sealTitle: "auth bug",
    });
    expect(closed.journal.records["ws-1"][0]).toMatchObject({
      state: "closed",
      title: "auth bug",
      endedAt: AT,
    });
    const start = state({
      workspaces: [journalWorkspace()],
      activeId: "ws-1",
    });
    expect(
      deckReducer(start, {
        type: "closeAgent",
        wsId: "ws-1",
        paneId: "pane-2",
        at: AT,
      }).journal,
    ).toBe(start.journal);
  });

  it("prunes a workspace journal on close", () => {
    const closed = deckReducer(boundState(), {
      type: "closeWorkspace",
      id: "ws-1",
      at: AT,
    });
    expect(closed.journal.records).toEqual({});
    expect(closed.journal.tail[closed.journal.tail.length - 1]).toMatchObject({
      e: "wsDeleted",
      wsId: "ws-1",
    });
  });

  it("creates a workspace without touching the journal — a minted id is never one it knows", () => {
    const bound = boundState();
    const created = deckReducer(bound, {
      type: "createWorkspace",
      workspace: { ...journalWorkspace(), id: "ws-a1b2c3d4", panes: [] },
      at: AT,
    });
    expect(created.workspaces.map((ws) => ws.id)).toContain("ws-a1b2c3d4");
    expect(created.journal).toBe(bound.journal);
  });

  it("keeps the live journal during deck hydrate", () => {
    const bound = boundState();
    const hydrated = deckReducer(bound, {
      type: "hydrate",
      state: state({
        workspaces: [journalWorkspace()],
        activeId: "ws-1",
      }),
    });
    expect(hydrated.journal).toBe(bound.journal);
  });

  it("hydrates records only for live workspaces, pruning a gone one's", () => {
    const restored = deckReducer(boundState(), {
      type: "hydrate",
      state: state({
        workspaces: [journalWorkspace()],
        activeId: "ws-1",
      }),
    });
    const hydrated = deckReducer(restored, {
      type: "hydrateJournal",
      records: {
        "ws-1": [closedRecord("past")],
        "ws-dead": [closedRecord("orphan")],
      },
      at: AT,
    });
    expect(Object.keys(hydrated.journal.records)).toEqual(["ws-1"]);
    expect(
      hydrated.journal.records["ws-1"]
        .map((record) => record.sessionId)
        .sort(),
    ).toEqual(["past", "s-1"]);
  });

  it("keeps another restored workspace's history when one closes first", () => {
    const restored = deckReducer(initialDeckState, {
      type: "hydrate",
      state: state({
        workspaces: [
          journalWorkspace(),
          { ...journalWorkspace(), id: "ws-2", name: "ws-2" },
        ],
        activeId: "ws-1",
      }),
    });
    const closed = deckReducer(restored, {
      type: "closeWorkspace",
      id: "ws-2",
      at: AT,
    });
    const hydrated = deckReducer(closed, {
      type: "hydrateJournal",
      records: { "ws-1": [closedRecord("keep-me")] },
      at: AT,
    });
    expect(
      hydrated.journal.records["ws-1"]?.map((record) => record.sessionId),
    ).toEqual(["keep-me"]);
  });

  it("flushes the journal outbox", () => {
    const bound = boundState();
    const flushed = deckReducer(bound, {
      type: "journalFlushed",
      count: bound.journal.tail.length,
    });
    expect(flushed.journal.tail).toEqual([]);
    expect(
      deckReducer(flushed, { type: "journalFlushed", count: 0 }),
    ).toBe(flushed);
  });
});

describe("deckReducer journal claims on addAgentPane", () => {
  it("claims a live record for a pane that arrives with a session", () => {
    // The pane's directory is its team's: the record is written from the
    // team the pane arrives on.
    const teamed: Workspace = {
      ...ws("ws-1", []),
      teams: [{ id: "team-1", name: "x", location: { kind: "attached", cwd: "/repo/wt", branch: "kd/x/9" } }],
    };
    const added = deckReducer(
      state({ workspaces: [teamed], activeId: "ws-1" }),
      {
        type: "addAgentPane",
        id: "ws-1",
        pane: {
          id: "pane-9",
          agentType: "kimi",
          team: { roleId: null, teamId: "team-1", role: "lead" },
          session: { id: "s-res", boundAt: AT },
        },
      },
    );
    expect(added.journal.records["ws-1"][0]).toMatchObject({
      agent: "kimi",
      sessionId: "s-res",
      cwd: "/repo/wt",
      branch: "kd/x/9",
      state: "live",
      paneId: "pane-9",
    });
  });

  it("keeps frozen metadata and records the new team when reclaiming a sealed record", () => {
    const start = state({
      workspaces: [
        {
          ...ws("ws-1", []),
          teams: [{ id: "team-1", name: "x", location: { kind: "attached", cwd: "/repo/wt" } }],
        },
      ],
      activeId: "ws-1",
      journal: {
        records: {
          "ws-1": [
            {
              agent: "kimi",
              sessionId: "s-res",
              cwd: "/repo/wt",
              team: "x",
              teamId: "team-old",
              title: "polish pass",
              transcriptPath: "/t/s-res",
              boundAt: "2026-07-18T00:00:00.000Z",
              state: "closed",
              endedAt: "2026-07-18T01:00:00.000Z",
            },
          ],
        },
        tail: [],
      },
    });
    const added = deckReducer(start, {
      type: "addAgentPane",
      id: "ws-1",
      pane: {
        id: "pane-9",
        agentType: "kimi",
        team: { roleId: null, teamId: "team-1", role: "lead" },
        session: { id: "s-res", boundAt: AT },
      },
    });
    expect(added.journal.records["ws-1"][0]).toMatchObject({
      state: "live",
      teamId: "team-1",
      title: "polish pass",
      transcriptPath: "/t/s-res",
      boundAt: AT,
    });
  });

  it("leaves the journal untouched for a pane without a session", () => {
    const start = state({
      workspaces: [ws("ws-1", [])],
      activeId: "ws-1",
    });
    const added = deckReducer(start, {
      type: "addAgentPane",
      id: "ws-1",
      pane: { id: "pane-9", agentType: "claude", team: { roleId: null, teamId: "team-ws-1", role: "lead" } },
    });
    expect(added.journal).toBe(start.journal);
  });
});
