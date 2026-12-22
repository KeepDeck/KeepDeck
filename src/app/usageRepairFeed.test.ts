import { afterEach, describe, expect, it, vi } from "vitest";
import type { UsageRepairOutcome } from "../ipc/generated/usage/UsageRepairOutcome";
import type { UsageRepairPick } from "../ipc/generated/usage/UsageRepairPick";
import type { UsageRepairs } from "../ipc/generated/usage/UsageRepairs";
import type { UsageSession } from "../ipc/generated/usage/UsageSession";
import type { UsageSessionFile } from "../ipc/generated/usage/UsageSessionFile";
import type { UsageAsk } from "../ipc/usageStatus";
import { repairRow, repairsOf } from "../presentation/stats/repairView.testSupport";

vi.mock("../ipc/log", () => ({ log: { warn: vi.fn() } }));
import { createUsageRepairFeed } from "./usageRepairFeed";

const session = (id: string): UsageSession => ({ agent: "claude", id });
const offer = (id: string) => {
  const { model, quarter, tokens } = repairRow();
  return { session: session(id), model, quarter, tokens };
};
const pick = (id: string): UsageRepairPick => ({ kind: "offered", ...offer(id) });
const DONE: UsageRepairOutcome = { kind: "decided", done: [1], notDone: [], copy: "a copy" };

afterEach(() => vi.clearAllMocks());

/** A feed over a core the case speaks for, with every step the feed took. */
function harness() {
  const steps: string[] = [];
  const core = {
    repairs: null as UsageRepairs | null,
    outcome: () => Promise.resolve(DONE),
    /** Whose files cannot be read. */
    broken: null as string | null,
    /** The files of a session are read only once this settles. */
    slow: Promise.resolve(),
    /** Files with rows do not get through. */
    refuses: false,
  };
  const [heard, askers] = [new Set<() => void>(), new Set<(ask: UsageAsk) => void>()];
  const on = <T>(listeners: Set<T>) => (listener: T) => {
    listeners.add(listener);
    return () => listeners.delete(listener);
  };
  let load: () => void = () => {};
  const loaded = new Promise<void>((resolve) => (load = resolve));
  const settled = () => new Promise((resolve) => setTimeout(resolve, 0));
  const file = (id: string): UsageSessionFile => ({ rows: [{ kind: "start", at: 1, name: id }] });
  const names = (files: readonly UsageSessionFile[]) => files.flatMap(({ rows }) => rows.map((row) => (row.kind === "start" ? row.name : row.kind))).join() || "nothing";
  const feed = createUsageRepairFeed({
    ledger: { repairs: () => core.repairs, subscribe: on(heard), onAsk: on(askers) },
    agentsLoaded: () => loaded,
    async files({ id }) {
      steps.push(`read ${id}`);
      await core.slow;
      if (id === core.broken) throw new Error("gone");
      return [file(id)];
    },
    doors: {
      pageReads() {
        steps.push(askers.size > 0 ? "can read" : "can read, and does not hear");
        return Promise.resolve();
      },
      filesRead(attempt, files) {
        steps.push(`${attempt}: ${names(files)}`);
        return core.refuses && files.length > 0 ? Promise.reject(new Error("no door")) : Promise.resolve();
      },
      apply(_picks, files) {
        steps.push(`apply with ${files.map(({ session: { id } }) => id).join()}`);
        return core.outcome();
      },
      keep() {
        steps.push("keep");
        return core.outcome();
      },
      undo(ids) {
        steps.push(`undo ${ids.join()}`);
        return core.outcome();
      },
    },
  });
  const askFor = (ask: UsageAsk) => {
    for (const listener of [...askers]) listener(ask);
  };
  return {
    feed,
    core,
    askFor,
    ask: (attempt: number, id: string) => askFor({ kind: "readFiles", attempt, session: session(id) }),
    settled,
    /** The steps since the last time this was asked. */
    steps: () => steps.splice(0),
    tells(repairs: UsageRepairs) {
      core.repairs = repairs;
      for (const listener of [...heard]) listener();
    },
    load: () => {
      load();
      return settled();
    },
    async started() {
      feed.start();
      load();
      await settled();
      steps.splice(0);
    },
  };
}

describe("what was counted twice", () => {
  it("is what the core told last, also before anybody was here to hear it", () => {
    const h = harness();
    h.core.repairs = repairsOf({ checking: true });
    h.feed.start();
    expect(h.feed.getSnapshot().repairs).toBe(h.core.repairs);
    const told = repairsOf({ offered: [repairRow()] });
    const changed = vi.fn();
    h.feed.subscribe(changed);
    h.tells(told);
    h.tells(told);
    expect(h.feed.getSnapshot().repairs).toBe(told);
    expect(changed, "news of the figures alone").toHaveBeenCalledTimes(1);
  });
});

describe("reading the files the core asks for", () => {
  it("begins once the agents are there, who say how they are read, and says so then", async () => {
    const h = harness();
    h.feed.start();
    await h.settled();
    h.ask(1, "a");
    await h.settled();
    expect(h.steps()).toEqual([]);
    await h.load();
    expect(h.steps()).toEqual(["can read"]);
    h.ask(2, "a");
    await h.settled();
    expect(h.steps()).toEqual(["read a", "2: a"]);
  });

  it("answers with none where they cannot be read, or not be handed over", async () => {
    const h = harness();
    await h.started();
    h.core.broken = "a";
    h.ask(1, "a");
    await h.settled();
    expect(h.steps()).toEqual(["read a", "1: nothing"]);
    h.core.refuses = true;
    h.ask(2, "b");
    await h.settled();
    expect(h.steps()).toEqual(["read b", "2: b", "2: nothing"]);
  });

  it("reads one session after the other", async () => {
    const h = harness();
    await h.started();
    let read: () => void = () => {};
    h.core.slow = new Promise((resolve) => (read = resolve));
    h.ask(1, "a");
    h.ask(2, "b");
    await h.settled();
    expect(h.steps()).toEqual(["read a"]);
    read();
    await h.settled();
    expect(h.steps()).toEqual(["1: a", "read b", "2: b"]);
  });

  it("leaves what others are asked to them", async () => {
    const h = harness();
    await h.started();
    h.askFor({ kind: "won", attempt: 1, awards: [] });
    await h.settled();
    expect(h.steps()).toEqual([]);
  });

  it("answers nothing once it is disposed", async () => {
    const h = harness();
    await h.started();
    let read: () => void = () => {};
    h.core.slow = new Promise((resolve) => (read = resolve));
    h.ask(1, "a");
    await h.settled();
    h.feed.dispose();
    h.ask(2, "b");
    read();
    await h.settled();
    expect(h.steps()).toEqual(["read a"]);

    const early = harness();
    early.feed.start();
    early.feed.dispose();
    await early.load();
    early.ask(1, "a");
    await early.feed.keep([offer("a")]);
    expect(early.steps()).toEqual([]);
  });
});

describe("deciding", () => {
  it("applies by the files read anew, each session's once, and tells what became of it", async () => {
    const h = harness();
    await h.started();
    const busy: boolean[] = [];
    h.feed.subscribe(() => busy.push(h.feed.getSnapshot().busy));
    await h.feed.apply([pick("a"), pick("a"), pick("b"), { kind: "decided", id: 4 }]);
    expect(h.steps()).toEqual(["read a", "read b", "apply with a,b"]);
    expect(busy).toEqual([true, false]);
    expect(h.feed.getSnapshot()).toMatchObject({ last: { did: "apply", outcome: DONE }, copy: "a copy" });
    h.feed.forget();
    expect(h.feed.getSnapshot()).toMatchObject({ last: null, copy: "a copy" });
  });

  it("keeps and undoes without reading any file", async () => {
    const h = harness();
    await h.started();
    await h.feed.keep([offer("a")]);
    await h.feed.undo([4]);
    expect(h.steps()).toEqual(["keep", "undo 4"]);
  });

  it.each([
    ["was not carried out", () => Promise.resolve<UsageRepairOutcome>({ kind: "notNow", why: { code: "limited" } }), { kind: "notNow" }],
    ["was answered by nobody", () => Promise.reject(new Error("no door")), null],
  ])("says of a decision that it %s, and goes on", async (_, outcome, told) => {
    const h = harness();
    await h.started();
    h.core.outcome = outcome;
    await h.feed.apply([pick("a")]);
    const { busy, last, copy } = h.feed.getSnapshot();
    expect({ busy, did: last?.did, copy }).toEqual({ busy: false, did: "apply", copy: null });
    if (told === null) expect(last?.outcome).toBeNull();
    else expect(last?.outcome).toMatchObject(told);
    h.steps();
    h.ask(1, "a");
    await h.settled();
    expect(h.steps()).toEqual(["read a", "1: a"]);
  });
});
