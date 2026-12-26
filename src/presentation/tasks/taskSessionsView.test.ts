import { describe, expect, it } from "vitest";
import type { AgentInfo } from "../../domain/agents";
import type { SessionRecord, SessionRecordBase } from "../../domain/journal";
import { taskSessionsView, type NamedIn } from "./taskSessionsView";

const CLAUDE: AgentInfo = { id: "claude", label: "Claude Code", command: "claude", features: [], installed: true, path: null, icon: { viewBox: "0 0 1 1", paths: [] } };
const NOW = 10_000_000;

const record = (sessionId: string, over: Partial<SessionRecordBase> = {}): SessionRecord => ({
  agent: "claude",
  sessionId,
  cwd: "/repo",
  team: "web",
  title: `Work ${sessionId}`,
  boundAt: "2026-12-01T10:00:00Z",
  state: "closed",
  endedAt: "2026-12-01T11:00:00Z",
  ...over,
});
const named = (sessionId: string, mtime = 1, over: Partial<NamedIn> = {}): NamedIn => ({
  agent: "claude",
  sessionId,
  reference: `/store/${sessionId}`,
  title: null,
  mtime,
  piece: "start \u0002task-1\u0003 now",
  ...over,
});
const viewOf = (records: SessionRecord[], mentions: NamedIn[], open = false) => taskSessionsView(records, mentions, [CLAUDE], NOW, open);
const ids = (count: number) => Array.from({ length: count }, (_, at) => `s${at + 1}`);

describe("the sessions a task is named in", () => {
  it("are nothing on the card when there are none, nor for one the workspace has no record of", () => {
    expect(viewOf([record("s1")], [])).toBeNull();
    expect(viewOf([record("s1")], [named("elsewhere"), named("s1", 1, { agent: "codex" })])).toBeNull();
  });

  it("are shown when up to three, the last to move first", () => {
    const view = viewOf(ids(3).map((id) => record(id)), [named("s1", 5), named("s2", 9), named("s3", 7)]);
    expect(view).toMatchObject({ heading: "Sessions", folds: false, folded: false });
    expect(view?.rows.map((row) => row.key)).toEqual(["claude:s2", "claude:s3", "claude:s1"]);
  });

  it("are counted and folded when more, until they are opened", () => {
    const records = ids(4).map((id) => record(id));
    const mentions = ids(4).map((id, at) => named(id, at));
    expect(viewOf(records, mentions)).toEqual({ heading: "Sessions 4", folds: true, folded: true, rows: [] });
    const open = viewOf(records, mentions, true);
    expect(open).toMatchObject({ heading: "Sessions 4", folds: true, folded: false });
    expect(open?.rows).toHaveLength(4);
  });

  it("say who ran, on what, for which team and when, with the words around the task's key", () => {
    const [row] = viewOf([record("s1")], [named("s1", NOW - 2 * 3_600_000)])?.rows ?? [];
    expect(row).toMatchObject({
      agent: { label: "Claude Code", icon: CLAUDE.icon },
      title: "Work s1",
      team: "web",
      when: { age: "2h ago" },
      parts: [
        { text: "start ", hit: false },
        { text: "task-1", hit: true },
        { text: " now", hit: false },
      ],
    });
    expect(row?.row.readLinks).toEqual(["/store/s1"]);
  });

  it("go by the index's title, then by the session's id, where the record has none; and by no team", () => {
    const bare = record("s1", { title: undefined, team: undefined });
    expect(viewOf([bare], [named("s1", 1, { title: "Asked first" })])?.rows[0]).toMatchObject({ title: "Asked first", team: null });
    expect(viewOf([bare], [named("s1")])?.rows[0]?.title).toBe("s1");
    // An agent's own name frozen as a title is none.
    expect(viewOf([record("s1", { title: "Claude Code" })], [named("s1", 1, { title: "Asked first" })])?.rows[0]?.title).toBe("Asked first");
  });
});
