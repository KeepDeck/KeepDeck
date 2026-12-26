import { historyStores } from "./historyStores";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { AgentHistory } from "@keepdeck/plugin-api";
import { createSessionIndexManager } from "./sessionIndexManager";
import type { IndexLookupAnswer, IndexLookupKey } from "../ipc/history";

/** A stand-in for an agent's plugin history surface — the manager only
 * forwards it to scanAgentHistories (mocked), never calls it, so every
 * method refuses. One per agent, the same object each time it is asked
 * for, so a case can say WHICH surface reached the scan. */
const histories = new Map<string, AgentHistory>();
const history = (agent: string): AgentHistory => {
  const known = histories.get(agent);
  if (known) return known;
  const notCalled = () => Promise.reject(new Error("not under test"));
  const made: AgentHistory = {
    listing: notCalled,
    describe: notCalled,
    content: notCalled,
    transcriptPage: notCalled,
  };
  histories.set(agent, made);
  return made;
};

/** A registry fake with a manual change signal: `set` swaps the
 * contributions and fires the subscribers, like the plugin registry does
 * when a plugin registers late. */
function fakeRegistry(
  contributions: Array<{ entry: { id: string; history?: AgentHistory } }>,
) {
  const listeners = new Set<() => void>();
  let list = contributions;
  return {
    set(next: typeof contributions) {
      list = next;
      for (const listener of [...listeners]) listener();
    },
    registry: {
      list: () => list,
      subscribe: (listener: () => void) => {
        listeners.add(listener);
        return () => {
          listeners.delete(listener);
        };
      },
    },
  };
}

const CONTRIBUTIONS = [
  { entry: { id: "claude", history: history("claude") } },
  { entry: { id: "codex", history: history("codex") } },
  { entry: { id: "kimi" } }, // a history-less contribution is never a source
];

/** The scan report shape the manager consumes (loosely typed — the
 * manager is the contract's consumer, this is its stand-in). */
type Report = {
  dropped: Array<{ agent: string; sessionId: string }>;
};

const scans = vi.hoisted(() => ({
  scanAgentHistories: vi.fn<
    (
      sources: Array<{ agentId: string; history: object }>,
      ops?: unknown,
      onProgress?: () => void,
    ) => Promise<Report>
  >(() => Promise.resolve({ dropped: [] })),
}));
vi.mock("./historyScan", () => scans);

/** A scan that hangs until `finish()` — for chaining/dedup tests. */
function hangingScan() {
  let finish!: () => void;
  scans.scanAgentHistories.mockImplementationOnce(
    () =>
      new Promise<Report>((resolve) => {
        finish = () => resolve({ dropped: [] });
      }),
  );
  return () => finish();
}

/** A scan that reports one landed batch mid-flight, then settles. */
function batchyScan() {
  let finish!: () => void;
  scans.scanAgentHistories.mockImplementationOnce(
    (...args) =>
      new Promise<Report>((resolve) => {
        args[2]?.(); // a batch landed
        finish = () => resolve({ dropped: [] });
      }),
  );
  return () => finish();
}

const sourcesOf = (call: number) =>
  scans.scanAgentHistories.mock.calls[call][0];

beforeEach(() => {
  scans.scanAgentHistories.mockReset();
  scans.scanAgentHistories.mockResolvedValue({ dropped: [] });
});

/** Let a settled scan's `.catch`/`.finally` chain (and the chained `run`
 * behind it) execute — a fixed number of microtask hops. */
const flush = async () => {
  for (let i = 0; i < 5; i++) await Promise.resolve();
};

describe("sessionIndexManager scope", () => {
  it("ensureFresh() sweeps every history-bearing contribution", () => {
    const { registry } = fakeRegistry(CONTRIBUTIONS);
    const manager = createSessionIndexManager(registry);
    manager.ensureFresh();
    expect(scans.scanAgentHistories).toHaveBeenCalledTimes(1);
    expect(sourcesOf(0).map((s) => s.agentId)).toEqual(["claude", "codex"]);
  });

  it("ensureFresh(agent) indexes only that agent's store", () => {
    const { registry } = fakeRegistry(CONTRIBUTIONS);
    const manager = createSessionIndexManager(registry);
    manager.ensureFresh("codex");
    expect(sourcesOf(0)).toEqual([{ agentId: "codex", history: history("codex") }]);
    expect(sourcesOf(0)[0].history).toBe(history("codex"));
  });
});

describe("sessionIndexManager revision and scanning", () => {
  it("a landed batch bumps the revision while still scanning; settle bumps again", async () => {
    const { registry } = fakeRegistry(CONTRIBUTIONS);
    const manager = createSessionIndexManager(registry);
    const listener = vi.fn();
    manager.subscribe(listener);

    const settle = batchyScan();
    manager.ensureFresh();
    // scanning=true fired, then the batch tick bumped the revision.
    expect(manager.snapshot()).toEqual({
      scanning: true,
      revision: 1,
      invalidated: new Set(),
    });
    expect(listener).toHaveBeenCalledTimes(2);

    settle();
    await flush();
    expect(manager.snapshot()).toEqual({
      scanning: false,
      revision: 2,
      invalidated: new Set(),
    });
  });

  it("the snapshot is identity-stable between changes", async () => {
    const { registry } = fakeRegistry(CONTRIBUTIONS);
    const manager = createSessionIndexManager(registry);
    manager.ensureFresh(); // resolves immediately
    await flush();
    const settled = manager.snapshot();
    expect(manager.snapshot()).toBe(settled); // same object, no churn
  });
});

describe("sessionIndexManager dedup and chaining", () => {
  it("a need covered by the running pass is deduped, not queued", async () => {
    const { registry } = fakeRegistry(CONTRIBUTIONS);
    const manager = createSessionIndexManager(registry);
    const settle = hangingScan();

    manager.ensureFresh(); // full sweep, hangs
    manager.ensureFresh("claude"); // covered by the sweep
    manager.ensureFresh(); // identical to the running need
    settle();
    await flush();
    expect(scans.scanAgentHistories).toHaveBeenCalledTimes(1);
  });

  it("a need the running pass does not cover chains behind it", async () => {
    const { registry } = fakeRegistry(CONTRIBUTIONS);
    const manager = createSessionIndexManager(registry);
    const settleFirst = hangingScan();

    manager.ensureFresh("claude"); // narrow, hangs
    manager.ensureFresh("codex"); // different agent — not covered
    expect(scans.scanAgentHistories).toHaveBeenCalledTimes(1);

    settleFirst();
    await flush();
    expect(scans.scanAgentHistories).toHaveBeenCalledTimes(2);
    expect(sourcesOf(1).map((s) => s.agentId)).toEqual(["codex"]);
  });

  it("two different queued needs merge into one full sweep", async () => {
    const { registry } = fakeRegistry(CONTRIBUTIONS);
    const manager = createSessionIndexManager(registry);
    const settleFirst = hangingScan();

    manager.ensureFresh("claude");
    manager.ensureFresh("codex");
    manager.ensureFresh("kimi"); // no store — but the merge already widened
    settleFirst();
    await flush();
    expect(scans.scanAgentHistories).toHaveBeenCalledTimes(2);
    expect(sourcesOf(1).map((s) => s.agentId)).toEqual(["claude", "codex"]);
  });

  it("the chained pass runs even after the first FAILED", async () => {
    const { registry } = fakeRegistry(CONTRIBUTIONS);
    const manager = createSessionIndexManager(registry);
    scans.scanAgentHistories.mockImplementationOnce(() =>
      Promise.reject(new Error("boom")),
    );

    manager.ensureFresh("claude");
    manager.ensureFresh("codex");
    await flush();
    // The rejection is swallowed (logged); the queued pass still runs.
    expect(scans.scanAgentHistories).toHaveBeenCalledTimes(2);
    expect(sourcesOf(1).map((s) => s.agentId)).toEqual(["codex"]);
  });
});

describe("sessionIndexManager readiness", () => {
  it("a need over an empty registry hangs, then runs when sources appear", () => {
    const { registry, set } = fakeRegistry([]);
    const manager = createSessionIndexManager(registry);

    manager.ensureFresh("claude");
    expect(scans.scanAgentHistories).not.toHaveBeenCalled();

    set([{ entry: { id: "claude", history: history("claude") } }]);
    expect(scans.scanAgentHistories).toHaveBeenCalledTimes(1);
    expect(sourcesOf(0).map((s) => s.agentId)).toEqual(["claude"]);
  });

  it("a registry change that adds no sources keeps the need hanging", () => {
    const { registry, set } = fakeRegistry([]);
    const manager = createSessionIndexManager(registry);

    manager.ensureFresh();
    set([{ entry: { id: "kimi" } }]); // registered, but no history surface
    expect(scans.scanAgentHistories).not.toHaveBeenCalled();
  });

  it("a need for an agent with no store resolves as a trivial pass", () => {
    const { registry } = fakeRegistry(CONTRIBUTIONS); // kimi has no history
    const manager = createSessionIndexManager(registry);
    manager.ensureFresh("kimi");
    // The registry HAS sources overall — this is "nothing to index", not
    // "not ready": an empty pass runs and settles.
    expect(scans.scanAgentHistories).toHaveBeenCalledTimes(1);
    expect(sourcesOf(0)).toEqual([]);
  });
});
describe("sessionIndexManager invalidation", () => {
  it("a pass whose PRUNE dropped sessions names them — the cache may devalue exactly those hits", async () => {
    // E2's red half, at the owner: the scan's report carries the keys
    // the index LOST, so the enrichment cache can drop exactly those
    // hits instead of trusting them forever. Absent this, a session
    // pruned while the app runs never reverts its hit to an absence.
    const { registry } = fakeRegistry(CONTRIBUTIONS);
    const manager = createSessionIndexManager(registry);
    scans.scanAgentHistories.mockImplementationOnce(async () => ({
      dropped: [{ agent: "claude", sessionId: "s-1" }],
    }));
    manager.ensureFresh();
    await flush();
    expect(manager.snapshot().invalidated?.has("claude:s-1")).toBe(true);
    // And a pass with NOTHING dropped keeps the previous invalidation
    // set's identity — no needless re-purge, no listener churn.
    const before = manager.snapshot().invalidated;
    scans.scanAgentHistories.mockImplementationOnce(async () => ({
      dropped: [],
    }));
    manager.ensureFresh("claude");
    await flush();
    expect(manager.snapshot().invalidated).toBe(before);
  });
});

describe("sessionIndexManager dispose", () => {
  it("stops the registry subscription and ignores later needs", () => {
    const { registry, set } = fakeRegistry([]);
    const manager = createSessionIndexManager(registry);
    manager.dispose();

    manager.ensureFresh();
    set([{ entry: { id: "claude", history: history("claude") } }]);
    expect(scans.scanAgentHistories).not.toHaveBeenCalled();
  });
});

describe("sessionIndexManager freshness", () => {
  /** A manager whose clock this test moves by hand. */
  function withClock(contributions = CONTRIBUTIONS) {
    const { registry, set } = fakeRegistry(contributions);
    let at = 1_000_000;
    const manager = createSessionIndexManager(registry, { now: () => at });
    return { manager, set, tick: (ms: number) => (at += ms) };
  }

  it("a need repeated inside the window does not scan again", async () => {
    const { manager, tick } = withClock();
    manager.ensureFresh("claude");
    await flush();
    expect(scans.scanAgentHistories).toHaveBeenCalledTimes(1);

    tick(30_000);
    manager.ensureFresh("claude");
    await flush();
    expect(scans.scanAgentHistories).toHaveBeenCalledTimes(1);
  });

  it("the window expires", async () => {
    const { manager, tick } = withClock();
    manager.ensureFresh("claude");
    await flush();

    tick(60_001);
    manager.ensureFresh("claude");
    await flush();
    expect(scans.scanAgentHistories).toHaveBeenCalledTimes(2);
  });

  it("invalidate retires the window, so a spawned session is never hidden", async () => {
    const { manager, tick } = withClock();
    manager.ensureFresh("claude");
    await flush();

    // The binding lane says a session came into being.
    manager.invalidate();
    tick(1);
    manager.ensureFresh("claude");
    await flush();
    expect(scans.scanAgentHistories).toHaveBeenCalledTimes(2);
  });

  it("a narrow pass never answers for the full sweep, but a full one answers for an agent", async () => {
    const { manager, tick } = withClock();
    manager.ensureFresh("claude");
    await flush();

    tick(1);
    manager.ensureFresh(); // the browser wants everyone — claude's pass says nothing about codex
    await flush();
    expect(scans.scanAgentHistories).toHaveBeenCalledTimes(2);
    expect(sourcesOf(1).map((s) => s.agentId)).toEqual(["claude", "codex"]);

    tick(1);
    manager.ensureFresh("codex"); // covered by the sweep that just ran
    await flush();
    expect(scans.scanAgentHistories).toHaveBeenCalledTimes(2);
  });

  it("a pass that was already running when the store moved does not arm the window", async () => {
    const { manager, tick } = withClock();
    const settle = hangingScan();
    manager.ensureFresh("claude");
    // The change lands mid-pass: this walk never saw it.
    manager.invalidate();
    settle();
    await flush();

    tick(1);
    manager.ensureFresh("claude");
    await flush();
    expect(scans.scanAgentHistories).toHaveBeenCalledTimes(2);
  });

  it("a need queued behind a pass that ends up covering it is dropped", async () => {
    const { manager } = withClock();
    const settle = hangingScan();
    manager.ensureFresh(); // full sweep starts
    manager.ensureFresh("claude"); // narrower, chains behind it
    settle();
    await flush();
    // The sweep answered the narrow need — running it too would re-walk a
    // store that was just walked.
    expect(scans.scanAgentHistories).toHaveBeenCalledTimes(1);
  });
});

describe("sessionIndexManager locateTranscript", () => {
  type Answer = { status: "hit"; transcriptPath: string | null } | { status: "absent" };
  /** A lookup answering from a table the test rewrites — what a scan
   * would have put into the index. */
  function withIndex(initial: Record<string, Answer> = {}) {
    const table: Record<string, Answer> = { ...initial };
    const lookup = vi.fn(async (keys: IndexLookupKey[]): Promise<IndexLookupAnswer[]> =>
      keys.map((key): IndexLookupAnswer => {
        const known = table[`${key.agent}:${key.sessionId}`];
        return known?.status === "hit"
          ? { ...key, status: "hit", reference: "ref", title: null, mtime: 0, transcriptPath: known.transcriptPath }
          : { ...key, status: "absent" };
      }),
    );
    const { registry } = fakeRegistry(CONTRIBUTIONS);
    const manager = createSessionIndexManager(registry, {
      lookup,
    });
    return { manager, table, lookup };
  }

  it("answers the path the index already knows, without walking a store", async () => {
    const { manager } = withIndex({ "claude:s": { status: "hit", transcriptPath: "/p/s.jsonl" } });
    await expect(manager.locateTranscript("claude", "s")).resolves.toBe("/p/s.jsonl");
    expect(scans.scanAgentHistories).not.toHaveBeenCalled();
  });

  it("a miss walks that agent's store once more, then answers what it found", async () => {
    const { manager, table } = withIndex();
    scans.scanAgentHistories.mockImplementationOnce(async () => {
      table["claude:s"] = { status: "hit", transcriptPath: "/p/s.jsonl" };
      return { dropped: [] };
    });
    await expect(manager.locateTranscript("claude", "s")).resolves.toBe("/p/s.jsonl");
    expect(scans.scanAgentHistories).toHaveBeenCalledTimes(1);
    expect(sourcesOf(0).map((s) => s.agentId)).toEqual(["claude"]);
  });

  it("a hit that declared no path is a miss too, and stays null when the walk finds none", async () => {
    const { manager } = withIndex({ "claude:s": { status: "hit", transcriptPath: null } });
    await expect(manager.locateTranscript("claude", "s")).resolves.toBeNull();
    expect(scans.scanAgentHistories).toHaveBeenCalledTimes(1);
  });

  it("walks again even inside the freshness window", async () => {
    const { manager } = withIndex();
    manager.ensureFresh("claude");
    await flush();
    expect(scans.scanAgentHistories).toHaveBeenCalledTimes(1);
    await manager.locateTranscript("claude", "s");
    expect(scans.scanAgentHistories).toHaveBeenCalledTimes(2);
  });

  it("the pass already walking does not answer: it may have passed the session before it was written", async () => {
    const { manager, table } = withIndex();
    const finishOld = hangingScan();
    manager.ensureFresh("claude");
    let found: string | null | undefined;
    void manager.locateTranscript("claude", "s").then((path) => (found = path));
    await flush();
    const finishNew = hangingScan();
    finishOld();
    await flush();
    await flush();
    // The old pass settled: not an answer yet — the new one is walking.
    expect(scans.scanAgentHistories).toHaveBeenCalledTimes(2);
    expect(found).toBeUndefined();
    table["claude:s"] = { status: "hit", transcriptPath: "/p/s.jsonl" };
    finishNew();
    await flush();
    await flush();
    expect(found).toBe("/p/s.jsonl");
  });

  it("an agent with no store answers null without a walk", async () => {
    const { manager } = withIndex();
    await expect(manager.locateTranscript("kimi", "s")).resolves.toBeNull();
    expect(scans.scanAgentHistories).not.toHaveBeenCalled();
  });

  it("dispose releases a waiter with the index as it is", async () => {
    const { manager } = withIndex();
    hangingScan();
    const pending = manager.locateTranscript("claude", "s");
    await flush();
    manager.dispose();
    await expect(pending).resolves.toBeNull();
  });
});

describe("shared history", () => {
  const stores = historyStores(["base", "second"].map((id) => ({
    id, features: [{ id: "session.history", label: "History", parameters: { storeId: "base" } }],
  })));
  const client = (id: string) => ({ entry: { id, history: history(id) } });

  it("picks one reader, shares freshness and invalidation and works with the alias alone", async () => {
    const { registry, set } = fakeRegistry([client("second"), client("base")]);
    const manager = createSessionIndexManager(registry, { stores: () => stores });
    manager.ensureFresh("second");
    await flush();
    expect(sourcesOf(0)).toEqual([{ agentId: "base", history: history("base"), aliases: ["second"] }]);
    manager.ensureFresh("base");
    expect(scans.scanAgentHistories).toHaveBeenCalledTimes(1);
    set([client("second")]);
    manager.invalidate("second");
    manager.ensureFresh("base");
    expect(sourcesOf(1)).toEqual([{ agentId: "base", history: history("second"), aliases: ["second"] }]);
    manager.dispose();
  });

  it("requires the owner to opt in and never groups unrelated stores by session id", () => {
    const lone = historyStores([{
      id: "second", features: [{ id: "session.history", label: "History", parameters: { storeId: "base" } }],
    }]);
    expect(lone.storeId("second")).toBe("second");
    expect(stores.storeId("other")).toBe("other");
  });
});
