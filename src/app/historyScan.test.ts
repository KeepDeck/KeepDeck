import { describe, expect, it, vi } from "vitest";
import type { AgentHistory } from "@keepdeck/plugin-api";
import { scanAgentHistories, type ScanIndexOps } from "./historyScan";
import type { CarriedRefInput } from "../ipc/history";
import { log } from "../ipc/log";
import { sessionIds } from "../testing/values.test-support";

vi.mock("../ipc/history", () => ({
  indexRefs: vi.fn(),
  indexUpsert: vi.fn(),
  indexCarry: vi.fn(),
  indexPrune: vi.fn(),
  indexSearch: vi.fn(),
  pluginsSqliteQuery: vi.fn(),
}));
vi.mock("../ipc/log", () => ({
  log: { warn: vi.fn(), info: vi.fn(), debug: vi.fn(), error: vi.fn() },
}));

const history = (over: Partial<AgentHistory> = {}): AgentHistory => ({
  list: async () => [
    { sessionId: "a", ref: "/s/a", mtime: 5, size: 10 },
    { sessionId: "b", ref: "/s/b", mtime: 9, size: 20 },
  ],
  describe: async (ref) => ({ cwd: `/cwd${ref}`, title: `t${ref}` }),
  content: async (ref) => `content of ${ref}`,
  transcript: async () => [],
  ...over,
});

const ops = (stored: { reference: string; mtime: number; size: number }[]) => {
  const upserts: unknown[] = [];
  const carries: unknown[] = [];
  const prunes: unknown[] = [];
  const dropped: Array<{ agent: string; sessionId: string }> = [];
  // A stored ref's last segment is its session id here, as `stub` builds it.
  const held = new Set(stored.map((r) => r.reference.slice(r.reference.lastIndexOf("/") + 1)));
  const mock: ScanIndexOps = {
    refs: vi.fn(async () => stored),
    upsert: vi.fn(async (_agent, rows) => {
      upserts.push(...rows);
    }),
    carry: vi.fn(async (_agent: string, rows: CarriedRefInput[]) => {
      carries.push(...rows);
      return rows.map((row) => held.has(row.sessionId));
    }),
    prune: vi.fn(async (agent: string, live: string[]) => {
      prunes.push(live);
      // Report every stored ref NOT in live as dropped — the double the
      // real index returns.
      const liveSet = new Set(live);
      return stored
        .filter((r) => !liveSet.has(r.reference))
        .map((r) => ({
          agent,
          sessionId: r.reference.slice(r.reference.lastIndexOf("/") + 1),
        }));
    }),
  };
  return { mock, upserts, carries, prunes, dropped };
};

const stub = (
  sessionId: string,
  mtime = 5,
  size = 10,
): { sessionId: string; ref: string; mtime: number; size: number } => ({
  sessionId,
  ref: `/s/${sessionId}`,
  mtime,
  size,
});

describe("scanAgentHistories — a session the plugin can no longer read (task-417)", () => {
  // codex compresses an old rollout: the session moves to `<file>.zst`, and
  // not a byte of it reads as text.
  const unreadable = (over: Partial<AgentHistory> = {}) => {
    const content = vi.fn(async () => "");
    return {
      content,
      history: history({
        list: async () => [{ sessionId: "a", ref: "/s/a.zst", mtime: 5, size: 4 }],
        describe: async (ref) => ({
          cwd: "",
          transcriptPath: ref,
          shortfall: [{ kind: "bytes", size: 4, readBytes: 0 }],
        }),
        content,
        ...over,
      }),
    };
  };

  it("keeps everything indexed of it, and only moves it to its new ref", async () => {
    const { mock, upserts, carries, prunes } = ops([{ reference: "/s/a", mtime: 5, size: 10 }]);
    const { history: codex, content } = unreadable();
    await scanAgentHistories([{ agentId: "codex", history: codex }], mock);

    expect(carries).toEqual([
      { sessionId: "a", reference: "/s/a.zst", transcriptPath: "/s/a.zst", mtime: 5, size: 4 },
    ]);
    // Nothing empty overwrites what was read before, and nothing is read
    // that cannot be.
    expect(upserts).toEqual([]);
    expect(content).not.toHaveBeenCalled();
    // Not a refusal: the prune runs, over the new ref.
    expect(prunes).toEqual([["/s/a.zst"]]);
  });

  it("indexes one it never held by its name alone — listed and resumable, never a refusal", async () => {
    const { mock, upserts, prunes } = ops([]);
    await scanAgentHistories([{ agentId: "codex", history: unreadable().history }], mock);

    expect(upserts).toEqual([
      {
        sessionId: "a",
        reference: "/s/a.zst",
        cwd: "",
        title: null,
        transcriptPath: "/s/a.zst",
        mtime: 5,
        size: 4,
        content: "",
      },
    ]);
    // A refusal would hold the prune off for as long as the file stays
    // unreadable — every pass.
    expect(prunes).toEqual([["/s/a.zst"]]);
  });

  it("indexes a session read part of the way from what it found, as before", async () => {
    const { mock, upserts, carries } = ops([]);
    const partial = history({
      list: async () => [{ sessionId: "a", ref: "/s/a", mtime: 5, size: 900 }],
      describe: async () => ({ cwd: "/repo", title: "t", shortfall: [{ kind: "bytes", size: 900, readBytes: 300 }] }),
    });
    await scanAgentHistories([{ agentId: "codex", history: partial }], mock);

    expect(carries).toEqual([]);
    expect(upserts).toMatchObject([{ sessionId: "a", cwd: "/repo", title: "t", content: "content of /s/a" }]);
  });
});

describe("scanAgentHistories", () => {
  it("opens only new/changed sessions, prunes vanished refs", async () => {
    const { mock, upserts, prunes } = ops([
      { reference: "/s/a", mtime: 5, size: 10 }, // unchanged → untouched
      { reference: "/s/gone", mtime: 1, size: 1 }, // vanished → pruned
    ]);
    await scanAgentHistories([{ agentId: "claude", history: history() }], mock);

    expect(upserts).toEqual([
      {
        sessionId: "b",
        reference: "/s/b",
        cwd: "/cwd/s/b",
        title: "t/s/b",
        transcriptPath: null,
        mtime: 9,
        size: 20,
        content: "content of /s/b",
      },
    ]);
    expect(prunes).toEqual([["/s/a", "/s/b"]]);
  });

  it("an empty listing over a non-empty index skips the prune", async () => {
    // Every agent's list() degrades a read failure to [] — indistinguishable
    // from "the CLI deleted every session". Pruning on it would wipe the
    // agent's whole history from the browser.
    const { mock, prunes } = ops([{ reference: "/s/a", mtime: 5, size: 10 }]);
    await scanAgentHistories(
      [{ agentId: "claude", history: history({ list: async () => [] }) }],
      mock,
    );
    expect(prunes).toEqual([]);
  });

  it("an empty listing over an empty index still prunes (a genuinely new agent)", async () => {
    const { mock, prunes } = ops([]);
    await scanAgentHistories(
      [{ agentId: "claude", history: history({ list: async () => [] }) }],
      mock,
    );
    // Nothing indexed, nothing to lose — the ordinary path stays exercised
    // so the guard can't silently widen.
    expect(prunes).toEqual([[]]);
  });

  it("a failing session skips; a failing agent doesn't sink the others", async () => {
    const { mock, upserts } = ops([]);
    await scanAgentHistories(
      [
        { agentId: "broken", history: history({ list: async () => { throw new Error("dead store"); } }) },
        {
          agentId: "claude",
          history: history({
            describe: async (ref) => {
              if (ref === "/s/a") throw new Error("torn");
              return { cwd: "/x" };
            },
          }),
        },
        // Companion for the partial-listing era: a PARTIAL agent is not a
        // failing one — it indexes what it read, prunes nothing, and no more
        // sinks its neighbors than a whole-store failure does.
        {
          agentId: "partial",
          history: history({
            listing: async () => ({ stubs: [stub("p")], complete: false }),
          }),
        },
      ],
      mock,
    );
    expect(sessionIds(upserts)).toEqual([
      "b",
      "p",
    ]);
  });

  it("an incomplete listing indexes what it read and prunes nothing", async () => {
    const { mock, upserts, prunes } = ops([
      { reference: "/s/a", mtime: 5, size: 10 },
      { reference: "/s/gone", mtime: 1, size: 1 },
    ]);
    await scanAgentHistories(
      [
        {
          agentId: "claude",
          history: history({
            listing: async () => ({ stubs: [stub("a"), stub("b")], complete: false }),
          }),
        },
      ],
      mock,
    );
    // b is new → described and upserted; gone vanished but the walk saw
    // only part of the store, so deleting it would be deleting the unread.
    expect(sessionIds(upserts)).toEqual(["b"]);
    expect(prunes).toEqual([]);
  });

  it("a complete listing prunes vanished refs, exactly as list() did", async () => {
    const { mock, prunes } = ops([
      { reference: "/s/a", mtime: 5, size: 10 },
      { reference: "/s/gone", mtime: 1, size: 1 },
    ]);
    await scanAgentHistories(
      [
        {
          agentId: "claude",
          history: history({
            listing: async () => ({ stubs: [stub("a"), stub("b")], complete: true }),
          }),
        },
      ],
      mock,
    );
    expect(prunes).toEqual([["/s/a", "/s/b"]]);
  });

  it("recovery: a partial pass deleted nothing, so the next complete pass catches up both ways", async () => {
    // Pass 1: b's directory unreadable — b never indexed, /s/gone never
    // pruned. Pass 2: everything reads — b lands AND the stale ref goes.
    const pass1 = ops([
      { reference: "/s/a", mtime: 5, size: 10 },
      { reference: "/s/gone", mtime: 1, size: 1 },
    ]);
    await scanAgentHistories(
      [
        {
          agentId: "claude",
          history: history({
            listing: async () => ({ stubs: [stub("a")], complete: false }),
          }),
        },
      ],
      pass1.mock,
    );
    expect(pass1.prunes).toEqual([]);

    const pass2 = ops([
      { reference: "/s/a", mtime: 5, size: 10 },
      { reference: "/s/gone", mtime: 1, size: 1 },
    ]);
    await scanAgentHistories(
      [
        {
          agentId: "claude",
          history: history({
            listing: async () => ({
              stubs: [stub("a"), stub("b", 9, 20)],
              complete: true,
            }),
          }),
        },
      ],
      pass2.mock,
    );
    expect(sessionIds(pass2.upserts)).toEqual(["b"]);
    expect(pass2.prunes).toEqual([["/s/a", "/s/b"]]);
  });

  it("an unreadable root — nothing read, incomplete — never prunes", async () => {
    // The most dangerous shape: an empty answer over a NON-empty index.
    // Were it complete, prune would read [] as "every session deleted"
    // and wipe the agent's whole history.
    const { mock, prunes } = ops([{ reference: "/s/a", mtime: 5, size: 10 }]);
    await scanAgentHistories(
      [
        {
          agentId: "claude",
          history: history({
            listing: async () => ({ stubs: [], complete: false }),
          }),
        },
      ],
      mock,
    );
    expect(prunes).toEqual([]);
  });

  it("a per-session refusal conservatively authorizes no prune — and says so", async () => {
    // The store's enumeration returns a LIVE, CHANGED session whose
    // describe refuses; the index additionally holds a session the
    // store no longer lists. Ingestion is incomplete, so the pass must
    // not authorize destructive prune — and the skip must be OBSERVABLE:
    // the warning names the refused count and says nothing was pruned.
    const { mock, prunes } = ops([
      { reference: "/s/gone", mtime: 1, size: 1 },
    ]);
    await scanAgentHistories(
      [
        {
          agentId: "claude",
          history: history({
            list: async () => [stub("live")],
            describe: async () => {
              throw new Error("read refused");
            },
          }),
        },
      ],
      mock,
    );
    expect(prunes).toEqual([]);
    const warned = vi
      .mocked(log.warn)
      .mock.calls.map((c) => c.join(" "))
      .find((m) => m.includes("sessions refused"));
    expect(warned).toContain("1 sessions refused — nothing pruned");
  });

  it("pruned sessions ride the report as dropped keys — the cache's invalidation signal", async () => {
    // The index holds a and b; the store now lists only a. Prune names
    // exactly b — not a count, the KEY, so a per-key answer cache can
    // devalue precisely what it lost.
    const { mock } = ops([
      { reference: "/s/a", mtime: 5, size: 10 },
      { reference: "/s/b", mtime: 9, size: 20 },
    ]);
    const report = await scanAgentHistories(
      [
        {
          agentId: "claude",
          history: history({
            list: async () => [{ sessionId: "a", ref: "/s/a", mtime: 5, size: 10 }],
          }),
        },
      ],
      mock,
    );
    expect(report.dropped).toEqual([{ agent: "claude", sessionId: "b" }]);
  });

  it("a listing() refusal falls back to list(), not to skipping the agent", async () => {
    // A slow external guest's realm timeout is a PERMANENT refusal —
    // without the fallback this agent's history would never update again.
    const { mock, upserts, prunes } = ops([]);
    await scanAgentHistories(
      [
        {
          agentId: "claude",
          history: history({
            listing: async () => {
              throw new Error("realm timeout");
            },
          }),
        },
      ],
      mock,
    );
    expect(sessionIds(upserts)).toEqual(["a", "b"]);
    expect(prunes).toEqual([["/s/a", "/s/b"]]);
  });

  it("names a describe that under-read, and indexes it anyway", async () => {
    // The mark on the facts was kept OUT of the index schema on the promise
    // that the scan would say it here — a stored mark outlives the reading
    // that made it and starts lying after the first rescan. Until this line
    // the promise went unpaid and the field was produced and buried in one
    // commit: no reader anywhere in production.
    vi.mocked(log.warn).mockClear();
    const { mock, upserts } = ops([]);
    await scanAgentHistories(
      [
        {
          agentId: "claude",
          history: history({
            list: async () => [{ sessionId: "big", ref: "/s/big", mtime: 1, size: 3 }],
            describe: async () => ({
              cwd: "/repo",
              title: "huge session",
              shortfall: [{ kind: "bytes", size: 10259690, readBytes: 8388608 }],
            }),
          }),
        },
      ],
      mock,
    );

    const said = vi
      .mocked(log.warn)
      .mock.calls.map((c) => c.join(" "))
      .find((m) => m.includes("describe read"));
    // The verb is the differentiator: this reading is the plugin's own, and
    // never stands in for the host's later trim of an honest full answer.
    expect(said).toContain(
      "claude big: describe read 8388608 of 10259690 bytes — facts may be incomplete, indexing continued",
    );
    // "indexing continued" is not decoration: the session still lands.
    expect(sessionIds(upserts)).toEqual(["big"]);
  });

  it("stays silent when the describe read everything it looked at", async () => {
    // Absence proves nothing about a session — most describes never touch a
    // body at all — but it must at least mean "this reading did not fall
    // short", or the line would cry on healthy data and be tuned out.
    vi.mocked(log.warn).mockClear();
    const { mock } = ops([]);
    await scanAgentHistories(
      [{ agentId: "claude", history: history({ list: async () => [stub("plain")] }) }],
      mock,
    );
    const said = vi
      .mocked(log.warn)
      .mock.calls.map((c) => c.join(" "))
      .find((m) => m.includes("describe read"));
    expect(said).toBeUndefined();
  });
});

describe("shared store upgrade", () => {
  const source = (complete: boolean) => ({
    agentId: "base",
    aliases: ["second"],
    history: history({ listing: async () => ({ stubs: [stub("a")], complete }) }),
  });

  it("re-reads conflicts even at the same stamp and skips the first prune", async () => {
    const { mock } = ops([{ reference: "/s/a", mtime: 5, size: 10 }]);
    const merge = vi.fn<NonNullable<ScanIndexOps["merge"]>>()
      .mockResolvedValueOnce({ status: "conflicts", ids: ["a"] })
      .mockResolvedValueOnce({ status: "merged", backup: "copy.sqlite" });
    await scanAgentHistories([source(true)], { ...mock, merge });
    expect(merge).toHaveBeenLastCalledWith("base", "second", [
      expect.objectContaining({ sessionId: "a", content: "content of /s/a" }),
    ]);
    expect(mock.upsert).not.toHaveBeenCalled();
    expect(mock.prune).not.toHaveBeenCalled();
  });

  it("leaves a conflicting store alone on incomplete enumeration", async () => {
    const { mock } = ops([]);
    await scanAgentHistories([source(false)], {
      ...mock,
      merge: async () => ({ status: "conflicts", ids: ["a"] }),
    });
    expect(mock.refs).not.toHaveBeenCalled();
    expect(mock.upsert).not.toHaveBeenCalled();
    expect(mock.prune).not.toHaveBeenCalled();
  });
});
