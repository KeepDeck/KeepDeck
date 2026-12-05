// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AccountUsage, AgentUsage } from "@keepdeck/plugin-api";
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
      // Answered: no retry is left pending, and the poll keeps its minute.
      await vi.advanceTimersByTimeAsync(LIMITS_POLL_MS - LIMITS_RETRY_MS[0] - LIMITS_RETRY_MS[1] - 1);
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
      await vi.advanceTimersByTimeAsync(LIMITS_POLL_MS - retried);
      expect(reads.count).toBe(2 + LIMITS_RETRY_MS.length);
      // The poll's own failure starts no new round of retries.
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
