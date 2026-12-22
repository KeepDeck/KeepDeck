// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from "vitest";
import type { AccountUsage, AgentUsage, LimitsRead } from "@keepdeck/plugin-api";
import { seatOnRoot } from "../domain/deck/teams/testSupport";
import { createWorkspaceInstance } from "../domain/workspaceInstance";
import { createDeckActions } from "./deckActions";
import { createDeckStore } from "./deckStore";

vi.mock("../ipc/log", () => ({ log: { warn: vi.fn(), info: vi.fn(), error: vi.fn() } }));
import { log } from "../ipc/log";
import type { LimitsAsk } from "./limitsFeed";
import { createLimitsReaderLane } from "./limitsReader";

const ACCOUNT: AccountUsage = { kind: "reported", windows: [], reportedAt: 1, sourcePaneId: "" };
const ANSWER: LimitsRead = { body: "{}", sourceAt: 1 };

afterEach(() => {
  vi.restoreAllMocks();
  vi.mocked(log.info).mockClear();
});
const settled = () => new Promise((resolve) => setTimeout(resolve, 0));

/** A lane over agents with these reads, and everything it told, in order.
 * `heard: false` leaves the feed's start open. */
function lane(reads: Record<string, () => Promise<LimitsRead>>, { live = [] as string[], heard = true } = {}) {
  const store = createDeckStore();
  const actions = createDeckActions(store);
  const start = (agentType: string, id: string) =>
    actions.createWorkspace(
      seatOnRoot({ id: `ws-${id}`, instance: createWorkspaceInstance(), name: id, cwd: "/repo", worktreeBaseDir: null, panes: [{ id, agentType }] }),
    );
  const stop = (id: string) => actions.suspendPanes(`ws-${id}`, [id]);
  live.forEach((agent, index) => start(agent, `live-${index}`));

  const usageOf = (read: () => Promise<LimitsRead>): AgentUsage => ({
    normalize: () => null,
    limits: {
      read,
      normalize: (body, reportedAt) => {
        if (body === "broken") throw new Error("cannot parse it");
        return body === "unread" ? null : { ...ACCOUNT, reportedAt };
      },
    },
  });
  let declared = new Map(Object.entries(reads).map(([agent, read]) => [agent, usageOf(read)]));
  const declarationListeners = new Set<() => void>();
  const declare = (next: Map<string, AgentUsage>) => {
    declared = next;
    for (const listener of [...declarationListeners]) listener();
  };
  const redeclare = (agent: string, read: () => Promise<LimitsRead>) => declare(new Map([...declared, [agent, usageOf(read)]]));
  const withdraw = (agent: string) => declare(new Map([...declared].filter(([id]) => id !== agent)));

  const told: unknown[][] = [];
  const note = (what: string) => (...said: unknown[]) => {
    told.push([what, ...said]);
    return Promise.resolve();
  };
  let ask: (ask: LimitsAsk) => void = () => {};
  const limits = createLimitsReaderLane(
    {
      deck: store,
      declarations: {
        current: () => declared,
        subscribe: (listener) => (declarationListeners.add(listener), () => declarationListeners.delete(listener)),
      },
    },
    {
      feed: {
        start: () => (heard ? Promise.resolve() : new Promise(() => {})),
        onAsk: (listener) => ((ask = listener), () => (ask = () => {})),
      },
      source: note("source"),
      runs: note("runs"),
      hidden: note("hidden"),
      readEnded: note("ended"),
    },
  );
  /** What was told since this was last asked. */
  const said = async () => {
    await settled();
    return told.splice(0);
  };
  return { limits, said, start, stop, redeclare, withdraw, ask: (word: LimitsAsk) => ask(word) };
}

describe("what the reader tells", () => {
  it("tells it all once the limits are heard, that the page is hidden before the sources", async () => {
    vi.spyOn(document, "hidden", "get").mockReturnValue(true);
    const { said } = lane({ kimi: async () => ANSWER }, { live: ["kimi"] });
    expect(await said()).toEqual([["hidden", true], ["source", "kimi", true], ["runs", "kimi", true]]);
  });

  it("tells nothing before the limits are heard: it would be forgotten", async () => {
    const { said, start } = lane({ kimi: async () => ANSWER }, { heard: false });
    start("kimi", "p-1");
    document.dispatchEvent(new Event("visibilitychange"));
    expect(await said()).toEqual([]);
  });

  it("tells an agent's first process and its last one's end, not each pane", async () => {
    const { said, start, stop } = lane({});
    await said();
    start("kimi", "p-1");
    start("kimi", "p-2");
    stop("p-1");
    expect(await said()).toEqual([["runs", "kimi", true]]);
    stop("p-2");
    expect(await said()).toEqual([["runs", "kimi", false]]);
  });

  it("tells a source replaced or gone, and leaves the others alone", async () => {
    const { said, redeclare, withdraw } = lane({ kimi: async () => ANSWER, codex: async () => ANSWER });
    await said();
    redeclare("kimi", async () => ANSWER);
    expect(await said()).toEqual([["source", "kimi", true]]);
    withdraw("kimi");
    expect(await said()).toEqual([["source", "kimi", false]]);
  });

  it("tells each time the page is hidden or shown", async () => {
    const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(false);
    const { said } = lane({});
    await said();
    hidden.mockReturnValue(true);
    document.dispatchEvent(new Event("visibilitychange"));
    expect(await said()).toEqual([["hidden", true]]);
  });
});

describe("a read asked for", () => {
  it("is made once and answered by its attempt, dated by the time its answer states", async () => {
    const read = vi.fn(async () => ({ body: "{}", sourceAt: 5 }));
    const { said, ask } = lane({ kimi: read });
    await said();
    ask({ kind: "read", attempt: 3, agent: "kimi" });
    expect(await said()).toEqual([["ended", 3, { ...ACCOUNT, reportedAt: 5 }]]);
    expect(read).toHaveBeenCalledTimes(1);
  });

  it("is dated by when it was asked where the answer states no time", async () => {
    const { said, ask } = lane({ kimi: async () => ({ body: "{}", sourceAt: Number.NaN }) });
    await said();
    const before = Date.now();
    ask({ kind: "read", attempt: 3, agent: "kimi" });
    const [ended] = await said();
    const reportedAt = Number(Reflect.get(Object(ended?.[2]), "reportedAt"));
    expect(reportedAt).toBeGreaterThanOrEqual(before);
    expect(reportedAt).toBeLessThanOrEqual(Date.now());
  });

  it("ends without an account when it fails, when its answer is none, and for an agent with no source", async () => {
    const answers = [() => Promise.reject(new Error("HTTP 401")), async () => ({ body: "unread", sourceAt: 1 }), async () => ({ body: "broken", sourceAt: 1 })];
    const { said, ask } = lane({ kimi: () => (answers.shift() ?? (async () => ANSWER))() });
    await said();
    for (const attempt of [1, 2, 3]) {
      ask({ kind: "read", attempt, agent: "kimi" });
      expect(await said()).toEqual([["ended", attempt, null]]);
    }
    ask({ kind: "read", attempt: 4, agent: "nobody" });
    expect(await said()).toEqual([["ended", 4, null]]);
  });

  it("is not answered once the lane is gone", async () => {
    let answer: (read: LimitsRead) => void = () => {};
    const { limits, said, ask, start } = lane({ kimi: () => new Promise((resolve) => (answer = resolve)) });
    await said();
    ask({ kind: "read", attempt: 1, agent: "kimi" });
    limits.dispose();
    answer(ANSWER);
    start("kimi", "p-1");
    expect(await said()).toEqual([]);
  });

  it("leaves a notice asked for to whoever tells the user", async () => {
    const { said, ask } = lane({ kimi: async () => ANSWER });
    await said();
    ask({ kind: "announce", attempt: 1, notice: { agent: "kimi", windowMinutes: 300, outAt: 2, resetsAt: null, judgedAt: 1 } });
    expect(await said()).toEqual([]);
  });
});

describe("what the reader logs", () => {
  it("says once that an agent's reads stopped working, and once that they work again", async () => {
    const bodies = ["unread", "unread", "{}", "{}", "broken"];
    const { said, ask } = lane({ kimi: async () => ({ body: bodies.shift() ?? "{}", sourceAt: 1 }) });
    await said();
    for (const attempt of [1, 2, 3, 4, 5]) {
      ask({ kind: "read", attempt, agent: "kimi" });
      await said();
    }
    expect(vi.mocked(log.info).mock.calls.map(([, message]) => message)).toEqual([
      expect.stringContaining("kimi's limits cannot be read: the answer is no account"),
      expect.stringContaining("kimi's limits are read again"),
      expect.stringContaining("kimi's limits cannot be read: cannot parse it"),
    ]);
  });
});
