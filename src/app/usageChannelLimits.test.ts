// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AccountUsage, AgentUsage, LimitsRead } from "@keepdeck/plugin-api";
import { createWorkspaceInstance } from "../domain/workspaceInstance";
import { seatOnRoot } from "../domain/deck/teams/testSupport";
import { createDeckActions } from "./deckActions";
import { createDeckStore } from "./deckStore";
import { createPaneAttribution } from "./paneAttribution";
import { createUsageManager } from "./usageManager";
import { createUsageSightings } from "./usageSightings";

vi.mock("../ipc/log", () => ({
  log: { debug: vi.fn(), warn: vi.fn(), info: vi.fn() },
}));
import { log } from "../ipc/log";
import { createUsageLimitsLane, LIMITS_POLL_MS, LIMITS_RETRY_MS } from "./usageChannelLimits";

const ACCOUNT: AccountUsage = { kind: "reported", windows: [], reportedAt: 1, sourcePaneId: "pane-1" };

describe("the limits lane's word on an answer that does not normalize", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => {
    vi.useRealTimers();
    vi.mocked(log.info).mockClear();
  });

  /** A deck with one live pane of `agent`, whose limits read answers and
   * normalizes as `normalizes` says at the moment of each read. */
  function lane(normalizes: { now: boolean }) {
    const store = createDeckStore();
    createDeckActions(store).createWorkspace(
      seatOnRoot({
        id: "ws-1",
        instance: createWorkspaceInstance(),
        name: "ws",
        cwd: "/repo",
        worktreeBaseDir: null,
        panes: [{ id: "pane-1", agentType: "kimi" }],
      }),
    );
    const declaration: AgentUsage = {
      normalize: () => null,
      limits: {
        read: () => Promise.resolve({ body: "{}", sourceAt: 1 }),
        normalize: () => (normalizes.now ? ACCOUNT : null),
      },
    };
    return createUsageLimitsLane({
      deck: store,
      attribution: createPaneAttribution({
        workspaces: () => store.getSnapshot().workspaces,
        reports: () => true,
        swapSources: () => [],
      }),
      bindings: { subscribe: () => () => {} },
      declarations: { current: () => new Map([["kimi", declaration]]), subscribe: () => () => {} },
      usage: createUsageManager(),
      sightings: createUsageSightings(),
      tailOf: () => undefined,
      companionOf: () => undefined,
    });
  }

  const said = () => vi.mocked(log.info).mock.calls.map(([, message]) => message);

  it("says it once when the answer stops normalizing, and once when it starts again", async () => {
    const normalizes = { now: false };
    const limits = lane(normalizes);
    try {
      await vi.advanceTimersByTimeAsync(0);
      await vi.advanceTimersByTimeAsync(LIMITS_POLL_MS);
      expect(said()).toEqual([expect.stringContaining("kimi limits poll: response did not normalize")]);

      normalizes.now = true;
      await vi.advanceTimersByTimeAsync(LIMITS_POLL_MS);
      await vi.advanceTimersByTimeAsync(LIMITS_POLL_MS);
      expect(said()).toEqual([
        expect.stringContaining("did not normalize"),
        expect.stringContaining("kimi limits poll: the response normalizes again"),
      ]);
    } finally {
      limits.dispose();
    }
  });

  it("says nothing of an answer that always normalizes", async () => {
    const limits = lane({ now: true });
    try {
      await vi.advanceTimersByTimeAsync(0);
      await vi.advanceTimersByTimeAsync(LIMITS_POLL_MS * 2);
      expect(said()).toEqual([]);
    } finally {
      limits.dispose();
    }
  });
});

describe("the limits lane after a failed read", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => {
    vi.useRealTimers();
    vi.mocked(log.info).mockClear();
  });

  /** A deck with one live kimi pane whose limits read fails on the asks
   * `fails` names (1-based), and answers the rest; counts every ask. */
  function lane(fails: (ask: number) => boolean) {
    const store = createDeckStore();
    const actions = createDeckActions(store);
    const workspace = (id: string, paneId: string) =>
      seatOnRoot({
        id,
        instance: createWorkspaceInstance(),
        name: id,
        cwd: "/repo",
        worktreeBaseDir: null,
        panes: [{ id: paneId, agentType: "kimi" }],
      });
    actions.createWorkspace(workspace("ws-1", "pane-1"));
    const reads = { count: 0 };
    const declaration: AgentUsage = {
      normalize: () => null,
      limits: {
        read: () => {
          reads.count += 1;
          return fails(reads.count)
            ? Promise.reject(new Error("kimi usages HTTP 401"))
            : Promise.resolve({ body: "{}", sourceAt: 1 });
        },
        normalize: () => ACCOUNT,
      },
    };
    const limits = createUsageLimitsLane({
      deck: store,
      attribution: createPaneAttribution({
        workspaces: () => store.getSnapshot().workspaces,
        reports: () => true,
        swapSources: () => [],
      }),
      bindings: { subscribe: () => () => {} },
      declarations: { current: () => new Map([["kimi", declaration]]), subscribe: () => () => {} },
      usage: createUsageManager(),
      sightings: createUsageSightings(),
      tailOf: () => undefined,
      companionOf: () => undefined,
    });
    /** The agent's pane goes, then another starts — kimi run anew. */
    const restart = () => {
      actions.suspendPanes("ws-1", ["pane-1"]);
      actions.createWorkspace(workspace("ws-2", "pane-2"));
    };
    return { limits, reads, restart };
  }

  const said = () => vi.mocked(log.info).mock.calls.map(([, message]) => message);

  it("asks again within seconds when an agent's read fails at its start, then keeps the poll's pace", async () => {
    // The read at the start meets kimi's expired token; kimi has refreshed
    // it by the second retry.
    const { limits, reads } = lane((ask) => ask <= 2 || ask === 4);
    try {
      await vi.advanceTimersByTimeAsync(0);
      expect(reads.count).toBe(1);
      await vi.advanceTimersByTimeAsync(LIMITS_RETRY_MS[0]);
      expect(reads.count).toBe(2);
      await vi.advanceTimersByTimeAsync(LIMITS_RETRY_MS[1]);
      expect(reads.count).toBe(3);
      // Answered: no retry is left pending; the next read is a poll later.
      await vi.advanceTimersByTimeAsync(LIMITS_POLL_MS - 1);
      expect(reads.count).toBe(3);
      await vi.advanceTimersByTimeAsync(1);
      expect(reads.count).toBe(4);
      // That poll fails: an answer in between earned a fresh round, from
      // its first, quickest retry.
      await vi.advanceTimersByTimeAsync(LIMITS_RETRY_MS[0]);
      expect(reads.count).toBe(5);
      expect(said()).toEqual([
        expect.stringContaining("kimi limits poll failed: Error: kimi usages HTTP 401"),
        expect.stringContaining("kimi limits poll: reads again"),
        expect.stringContaining("kimi limits poll failed"),
        expect.stringContaining("kimi limits poll: reads again"),
      ]);
    } finally {
      limits.dispose();
    }
  });

  it("stops retrying after its few attempts: a read that keeps failing is asked once a poll", async () => {
    const { limits, reads, restart } = lane(() => true);
    try {
      await vi.advanceTimersByTimeAsync(0);
      const retried = LIMITS_RETRY_MS.reduce((sum, delay) => sum + delay, 0);
      await vi.advanceTimersByTimeAsync(retried);
      expect(reads.count).toBe(1 + LIMITS_RETRY_MS.length);
      // Spent: the next read is a poll after the last, and its failure
      // starts no new round of retries.
      await vi.advanceTimersByTimeAsync(LIMITS_POLL_MS - 1);
      expect(reads.count).toBe(1 + LIMITS_RETRY_MS.length);
      await vi.advanceTimersByTimeAsync(1);
      expect(reads.count).toBe(2 + LIMITS_RETRY_MS.length);
      await vi.advanceTimersByTimeAsync(LIMITS_POLL_MS - 1);
      expect(reads.count).toBe(2 + LIMITS_RETRY_MS.length);
      // Said once, not once a read.
      expect(said()).toEqual([expect.stringContaining("kimi limits poll failed")]);
      // Started anew, the agent is asked at once and gets its retries again.
      const before = reads.count;
      restart();
      await vi.advanceTimersByTimeAsync(0);
      expect(reads.count).toBe(before + 1);
      await vi.advanceTimersByTimeAsync(LIMITS_RETRY_MS[0]);
      expect(reads.count).toBe(before + 2);
    } finally {
      limits.dispose();
    }
  });

  it("leaves no retry behind when disposed", async () => {
    const { limits, reads } = lane((ask) => ask === 1);
    await vi.advanceTimersByTimeAsync(0);
    expect(vi.getTimerCount()).toBeGreaterThan(0);
    limits.dispose();
    expect(vi.getTimerCount()).toBe(0);
    await vi.advanceTimersByTimeAsync(LIMITS_POLL_MS);
    expect(reads.count).toBe(1);
  });
});

describe("the limits lane's reads across agents and runs", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
    vi.mocked(log.info).mockClear();
  });

  const ANSWER: LimitsRead = { body: "{}", sourceAt: 1 };
  /** An answer that is no account — a document the plugin cannot read. */
  const UNREAD: LimitsRead = { body: "legacy", sourceAt: 1 };
  /** An answer the plugin's normalizer throws on. */
  const BROKEN: LimitsRead = { body: "broken", sourceAt: 1 };
  /** An answer with a limit in it, as sent at `sourceAt`. */
  const LIMITED: LimitsRead = { body: "limited", sourceAt: 1 };

  /** A lane over agents with these reads, `live` of them with a live pane
   * from the start; counts each agent's reads. */
  function lane(reads: Record<string, () => Promise<LimitsRead>>, live: readonly string[] = []) {
    const store = createDeckStore();
    const actions = createDeckActions(store);
    let made = 0;
    /** A new workspace with one live pane of `agentType`: its ids. */
    const start = (agentType: string) => {
      made += 1;
      const ids = { wsId: `ws-${made}`, paneId: `pane-${made}` };
      actions.createWorkspace(
        seatOnRoot({
          id: ids.wsId,
          instance: createWorkspaceInstance(),
          name: ids.wsId,
          cwd: "/repo",
          worktreeBaseDir: null,
          panes: [{ id: ids.paneId, agentType }],
        }),
      );
      return ids;
    };
    const stop = ({ wsId, paneId }: { wsId: string; paneId: string }) => actions.suspendPanes(wsId, [paneId]);
    for (const agentType of live) start(agentType);
    const count: Record<string, number> = {};
    const declaration = (agentId: string, read: () => Promise<LimitsRead>): AgentUsage => ({
      normalize: () => null,
      limits: {
        read: () => {
          count[agentId] = (count[agentId] ?? 0) + 1;
          return read();
        },
        normalize: (body, sourceAt) => {
          if (body === BROKEN.body) throw new Error("cannot read it");
          if (body === LIMITED.body) return { ...ACCOUNT, reportedAt: sourceAt, windows: [{ usedPct: 5, resetsAt: null, windowMinutes: 300 }] };
          return body === ANSWER.body ? ACCOUNT : null;
        },
      },
    });
    let declared = new Map(Object.entries(reads).map(([agentId, read]) => [agentId, declaration(agentId, read)]));
    const listeners = new Set<() => void>();
    /** The agent's limits source replaced, as a plugin reload does. */
    const redeclare = (agentId: string, read: () => Promise<LimitsRead>) => {
      declared = new Map([...declared, [agentId, declaration(agentId, read)]]);
      for (const listener of listeners) listener();
    };
    const usage = createUsageManager();
    const limits = createUsageLimitsLane({
      deck: store,
      attribution: createPaneAttribution({
        workspaces: () => store.getSnapshot().workspaces,
        reports: () => true,
        swapSources: () => [],
      }),
      bindings: { subscribe: () => () => {} },
      declarations: {
        current: () => declared,
        subscribe: (listener) => (listeners.add(listener), () => listeners.delete(listener)),
      },
      usage,
      sightings: createUsageSightings(),
      tailOf: () => undefined,
      companionOf: () => undefined,
    });
    const account = (agentId: string) => usage.getSnapshot().accounts.get(agentId);
    return { limits, count, start, stop, redeclare, account };
  }

  it("lets one answer serve the boot and a start right after it; a second pane asks nothing", async () => {
    const { limits, count, start } = lane({ kimi: () => Promise.resolve(ANSWER) });
    try {
      await vi.advanceTimersByTimeAsync(0);
      expect(count.kimi).toBe(1);
      await vi.advanceTimersByTimeAsync(1);
      start("kimi");
      await vi.advanceTimersByTimeAsync(0);
      expect(count.kimi).toBe(1);
      start("kimi");
      // Asked again a poll after the boot read answered.
      await vi.advanceTimersByTimeAsync(LIMITS_POLL_MS - 2);
      expect(count.kimi).toBe(1);
      await vi.advanceTimersByTimeAsync(1);
      expect(count.kimi).toBe(2);
    } finally {
      limits.dispose();
    }
  });

  it("counts only an answer that gave an account: a start after one that gave none reads at once", async () => {
    let answer = UNREAD;
    const { limits, count, start } = lane({ kimi: () => Promise.resolve(answer) });
    try {
      await vi.advanceTimersByTimeAsync(0);
      expect(count.kimi).toBe(1);
      answer = ANSWER;
      await vi.advanceTimersByTimeAsync(1_000);
      start("kimi");
      await vi.advanceTimersByTimeAsync(0);
      expect(count.kimi).toBe(2);
    } finally {
      limits.dispose();
    }
  });

  it("retries an answer that is no account, or that the plugin throws on, as a failed read", async () => {
    const answers = [UNREAD, BROKEN, ANSWER];
    const { limits, count, account } = lane({ kimi: () => Promise.resolve(answers.shift() ?? ANSWER) }, ["kimi"]);
    try {
      await vi.advanceTimersByTimeAsync(0);
      expect(count.kimi).toBe(1);
      await vi.advanceTimersByTimeAsync(LIMITS_RETRY_MS[0]);
      expect(count.kimi).toBe(2);
      await vi.advanceTimersByTimeAsync(LIMITS_RETRY_MS[1]);
      expect(count.kimi).toBe(3);
      expect(account("kimi")).toEqual(ACCOUNT);
    } finally {
      limits.dispose();
    }
  });

  it("reads a replaced source at once, whatever the one before it answered", async () => {
    const { limits, count, redeclare } = lane({ kimi: () => Promise.resolve(ANSWER) }, ["kimi"]);
    try {
      await vi.advanceTimersByTimeAsync(0);
      expect(count.kimi).toBe(1);
      await vi.advanceTimersByTimeAsync(1_000);
      redeclare("kimi", () => Promise.resolve(ANSWER));
      await vi.advanceTimersByTimeAsync(0);
      expect(count.kimi).toBe(2);
      // One poller still: the next read is a poll after the new answer.
      await vi.advanceTimersByTimeAsync(LIMITS_POLL_MS - 1);
      expect(count.kimi).toBe(2);
      await vi.advanceTimersByTimeAsync(1);
      expect(count.kimi).toBe(3);
    } finally {
      limits.dispose();
    }
  });

  it("stamps an answer's limits with when it came back: the latest they can have been read", async () => {
    const sentAt = Date.now();
    const { limits, account } = lane({
      kimi: () => new Promise((resolve) => setTimeout(() => resolve({ ...LIMITED, sourceAt: sentAt }), 4_000)),
    });
    try {
      await vi.advanceTimersByTimeAsync(4_000);
      expect(account("kimi")).toMatchObject({ reportedAt: sentAt, windows: [{ readBy: sentAt + 4_000 }] });
    } finally {
      limits.dispose();
    }
  });

  it("reads at once when an agent starts a poll or more after its last answer", async () => {
    const { limits, count, start } = lane({ kimi: () => Promise.resolve(ANSWER) });
    try {
      await vi.advanceTimersByTimeAsync(LIMITS_POLL_MS);
      expect(count.kimi).toBe(1);
      start("kimi");
      await vi.advanceTimersByTimeAsync(0);
      expect(count.kimi).toBe(2);
    } finally {
      limits.dispose();
    }
  });

  it("leaves an agent's spent retries alone when another agent starts", async () => {
    const { limits, count, start } = lane(
      { kimi: () => Promise.reject(new Error("HTTP 401")), codex: () => Promise.resolve(ANSWER) },
      ["kimi"],
    );
    try {
      const retried = LIMITS_RETRY_MS.reduce((sum, delay) => sum + delay, 0);
      await vi.advanceTimersByTimeAsync(retried + 1);
      expect(count).toEqual({ kimi: 1 + LIMITS_RETRY_MS.length, codex: 1 });
      start("codex");
      // kimi is asked a poll after its last failure, not at codex's start
      // nor a retry after it.
      await vi.advanceTimersByTimeAsync(LIMITS_POLL_MS - 2);
      expect(count.kimi).toBe(1 + LIMITS_RETRY_MS.length);
      await vi.advanceTimersByTimeAsync(1);
      expect(count.kimi).toBe(2 + LIMITS_RETRY_MS.length);
    } finally {
      limits.dispose();
    }
  });

  it("lets a stopped run's late failure schedule nothing for the agent's next run", async () => {
    const pending: ((error: Error) => void)[] = [];
    const { limits, count, start, stop } = lane(
      { kimi: () => new Promise<LimitsRead>((_, reject) => pending.push(reject)) },
      ["kimi"],
    );
    try {
      await vi.advanceTimersByTimeAsync(0);
      expect(count.kimi).toBe(1);
      await vi.advanceTimersByTimeAsync(1_000);
      stop({ wsId: "ws-1", paneId: "pane-1" });
      start("kimi");
      // The new run's read waits for the old run's.
      await vi.advanceTimersByTimeAsync(2_000);
      expect(count.kimi).toBe(1);
      pending[0]?.(new Error("HTTP 401"));
      await vi.advanceTimersByTimeAsync(0);
      expect(count.kimi).toBe(2);
      await vi.advanceTimersByTimeAsync(1_000);
      pending[1]?.(new Error("HTTP 401"));
      await vi.advanceTimersByTimeAsync(0);
      // One ask pending — the new run's own first retry, a full step away.
      expect(vi.getTimerCount()).toBe(1);
      await vi.advanceTimersByTimeAsync(LIMITS_RETRY_MS[0] - 1);
      expect(count.kimi).toBe(2);
      await vi.advanceTimersByTimeAsync(1);
      expect(count.kimi).toBe(3);
    } finally {
      limits.dispose();
    }
  });

  it("drops a stopped run's late answer: the run after it asks for itself", async () => {
    // Started anew — perhaps under another login — while its read was out.
    let answer: (read: LimitsRead) => void = () => {};
    const { limits, count, start, stop, account } = lane(
      { kimi: () => new Promise<LimitsRead>((resolve) => (answer = resolve)) },
      ["kimi"],
    );
    try {
      await vi.advanceTimersByTimeAsync(0);
      await vi.advanceTimersByTimeAsync(1_000);
      stop({ wsId: "ws-1", paneId: "pane-1" });
      start("kimi");
      answer(ANSWER);
      await vi.advanceTimersByTimeAsync(0);
      expect(account("kimi")).toBeUndefined();
      expect(count.kimi).toBe(2);
      answer(ANSWER);
      await vi.advanceTimersByTimeAsync(0);
      expect(account("kimi")).toEqual(ACCOUNT);
    } finally {
      limits.dispose();
    }
  });

  it("says a failing agent reads again only once an answer gives an account", async () => {
    const answers = [BROKEN, BROKEN, ANSWER];
    const { limits } = lane({ kimi: () => Promise.resolve(answers.shift() ?? ANSWER) }, ["kimi"]);
    try {
      await vi.advanceTimersByTimeAsync(LIMITS_RETRY_MS[0] + LIMITS_RETRY_MS[1]);
      expect(vi.mocked(log.info).mock.calls.map(([, message]) => message)).toEqual([
        expect.stringContaining("kimi limits poll failed: Error: cannot read it"),
        expect.stringContaining("kimi limits poll: reads again"),
      ]);
    } finally {
      limits.dispose();
    }
  });

  it("asks nothing for a run that stops while its read waits for another", async () => {
    const pending: ((error: Error) => void)[] = [];
    const { limits, count, start, stop } = lane({
      kimi: () => new Promise<LimitsRead>((_, reject) => pending.push(reject)),
    });
    try {
      await vi.advanceTimersByTimeAsync(0);
      expect(count.kimi).toBe(1);
      // Started while the boot read is out, and stopped before it is in.
      const run = start("kimi");
      await vi.advanceTimersByTimeAsync(0);
      stop(run);
      pending[0]?.(new Error("HTTP 401"));
      await vi.advanceTimersByTimeAsync(LIMITS_POLL_MS);
      expect(count.kimi).toBe(1);
    } finally {
      limits.dispose();
    }
  });

  it("reads the new source at once when the source changes while a read is out", async () => {
    let answer: (read: LimitsRead) => void = () => {};
    const { limits, count, redeclare, account } = lane(
      { kimi: () => new Promise<LimitsRead>((resolve) => (answer = resolve)) },
      ["kimi"],
    );
    try {
      await vi.advanceTimersByTimeAsync(0);
      expect(count.kimi).toBe(1);
      redeclare("kimi", () => new Promise<LimitsRead>(() => {}));
      // The old source's answer is dropped, and the new source asked.
      answer(ANSWER);
      await vi.advanceTimersByTimeAsync(0);
      expect(account("kimi")).toBeUndefined();
      expect(count.kimi).toBe(2);
    } finally {
      limits.dispose();
    }
  });

  it("keeps a read out, or a retry pending, as it is when the page is shown", async () => {
    const pending: ((error: Error) => void)[] = [];
    const { limits, count } = lane(
      { kimi: () => new Promise<LimitsRead>((_, reject) => pending.push(reject)) },
      ["kimi"],
    );
    try {
      await vi.advanceTimersByTimeAsync(0);
      document.dispatchEvent(new Event("visibilitychange"));
      pending[0]?.(new Error("HTTP 401"));
      await vi.advanceTimersByTimeAsync(0);
      expect(count.kimi).toBe(1);
      document.dispatchEvent(new Event("visibilitychange"));
      await vi.advanceTimersByTimeAsync(LIMITS_RETRY_MS[0] - 1);
      expect(count.kimi).toBe(1);
      await vi.advanceTimersByTimeAsync(1);
      expect(count.kimi).toBe(2);
    } finally {
      limits.dispose();
    }
  });

  it("holds a read that falls due while the page is hidden until it is shown, then reads once", async () => {
    const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(false);
    const { limits, count } = lane({ kimi: () => Promise.resolve(ANSWER) }, ["kimi"]);
    try {
      await vi.advanceTimersByTimeAsync(0);
      expect(count.kimi).toBe(1);
      hidden.mockReturnValue(true);
      await vi.advanceTimersByTimeAsync(LIMITS_POLL_MS * 2);
      expect(count.kimi).toBe(1);
      hidden.mockReturnValue(false);
      document.dispatchEvent(new Event("visibilitychange"));
      document.dispatchEvent(new Event("visibilitychange"));
      await vi.advanceTimersByTimeAsync(0);
      expect(count.kimi).toBe(2);
      // Shown before the next poll: that poll keeps its time.
      document.dispatchEvent(new Event("visibilitychange"));
      await vi.advanceTimersByTimeAsync(LIMITS_POLL_MS - 1);
      expect(count.kimi).toBe(2);
      await vi.advanceTimersByTimeAsync(1);
      expect(count.kimi).toBe(3);
    } finally {
      limits.dispose();
    }
  });
});
