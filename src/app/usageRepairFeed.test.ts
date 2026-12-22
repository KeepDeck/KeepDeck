import { afterEach, describe, expect, it, vi } from "vitest";
import type { LedgerStatus } from "../ipc/generated/usage/LedgerStatus";
import type { UsageRepairNotNow } from "../ipc/generated/usage/UsageRepairNotNow";
import type { UsageRepairOutcome } from "../ipc/generated/usage/UsageRepairOutcome";
import type { UsageRepairPick } from "../ipc/generated/usage/UsageRepairPick";
import type { UsageRepairs } from "../ipc/generated/usage/UsageRepairs";
import type { UsageSession } from "../ipc/generated/usage/UsageSession";
import type { UsageSessionFile } from "../ipc/generated/usage/UsageSessionFile";
import { statusOf } from "../presentation/stats/ledgerStatus.testSupport";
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

/** A feed over a core that names `suspects`, with every step it took. */
function harness() {
  const steps: string[] = [];
  const core = {
    status: statusOf() as LedgerStatus | null,
    suspects: ["a", "b"] as string[] | null,
    repairs: repairsOf() as UsageRepairs,
    outcome: () => Promise.resolve(DONE),
    /** What the ledger answers to a check, by the session. */
    checks: new Map<string, () => Promise<boolean>>(),
    /** Whose files cannot be read. */
    broken: null as string | null,
  };
  const heard = new Set<() => void>();
  let load: () => void = () => {};
  const loaded = new Promise<void>((resolve) => (load = resolve));
  const settled = () => new Promise((resolve) => setTimeout(resolve, 0));
  const file = (id: string): UsageSessionFile => ({ rows: [{ kind: "start", at: 1, name: id }] });
  const feed = createUsageRepairFeed({
    ledger: {
      status: () => core.status,
      subscribe(listener) {
        heard.add(listener);
        return () => heard.delete(listener);
      },
    },
    agentsLoaded: () => loaded,
    files({ id }) {
      if (id === core.broken) return Promise.reject(new Error("gone"));
      return Promise.resolve([file(id)]);
    },
    doors: {
      list: () => Promise.resolve(core.repairs),
      suspects() {
        steps.push("suspects");
        return Promise.resolve(core.suspects?.map(session) ?? null);
      },
      check({ id }, files) {
        expect(files).toEqual(id === core.broken ? [] : [file(id)]);
        steps.push(`check ${id}`);
        return core.checks.get(id)?.() ?? Promise.resolve(true);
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
  return {
    feed,
    core,
    /** The steps since the last time this was asked. */
    steps: () => steps.splice(0),
    settled,
    news() {
      for (const listener of [...heard]) listener();
      return settled();
    },
    async started() {
      feed.start();
      load();
      await settled();
    },
    load: () => {
      load();
      return settled();
    },
  };
}

describe("looking for what was counted twice", () => {
  it("looks through every session named, once per start and with nobody watching", async () => {
    const h = harness();
    await h.started();
    expect(h.steps()).toEqual(["suspects", "check a", "check b"]);
    expect(h.feed.getSnapshot().repairs).toBe(h.core.repairs);
    await h.news();
    expect(h.steps()).toEqual([]);
  });

  it("waits for the agents, who say how a session's files are read", async () => {
    const h = harness();
    h.feed.start();
    await h.news();
    expect(h.steps()).toEqual([]);
    await h.load();
    expect(h.steps()).toEqual(["suspects", "check a", "check b"]);
  });

  it("waits for a ledger that takes changes, and never asks one left as it was", async () => {
    const h = harness();
    h.core.status = null;
    await h.started();
    for (const over of [{ loading: true }, { trouble: { code: "busy" } }, { limited: { code: "unsound" } }] satisfies Partial<LedgerStatus>[]) {
      h.core.status = statusOf(over);
      await h.news();
    }
    expect(h.steps()).toEqual([]);
    h.core.status = statusOf();
    await h.news();
    expect(h.steps()).toEqual(["suspects", "check a", "check b"]);
  });

  it("asks again with the next news where the ledger could not tell", async () => {
    const h = harness();
    h.core.suspects = null;
    await h.started();
    expect(h.steps()).toEqual(["suspects"]);
    h.core.suspects = ["a"];
    await h.news();
    expect(h.steps()).toEqual(["suspects", "check a"]);
  });

  it("tells of a session whose files cannot be read that there are none, and goes on", async () => {
    const h = harness();
    h.core.broken = "a";
    await h.started();
    expect(h.steps()).toEqual(["suspects", "check a", "check b"]);
    await h.feed.apply([pick("a")]);
    expect(h.steps()).toEqual(["apply with a", "check a"]);
    expect(h.feed.getSnapshot().last?.outcome).toBe(DONE);
  });

  it("asks for all of them again with the next news where the ledger turned one away", async () => {
    const h = harness();
    h.core.checks.set("a", () => Promise.resolve(false));
    await h.started();
    expect(h.steps()).toEqual(["suspects", "check a"]);
    h.core.checks.clear();
    await h.news();
    expect(h.steps()).toEqual(["suspects", "check a", "check b"]);
    // The same after a decision that went well.
    h.core.checks.set("a", () => Promise.resolve(false));
    await h.feed.apply([pick("a")]);
    expect(h.steps()).toEqual(["apply with a", "check a"]);
    h.core.checks.clear();
    await h.news();
    expect(h.steps()).toEqual(["suspects", "check a", "check b"]);
    await h.news();
    expect(h.steps()).toEqual([]);
  });

  it("goes on with the others where a check breaks, and tells what is known", async () => {
    const h = harness();
    h.core.checks.set("a", () => Promise.reject(new Error("no door")));
    await h.started();
    expect(h.steps()).toEqual(["suspects", "check a", "check b"]);
    expect(h.feed.getSnapshot().repairs).toBe(h.core.repairs);
    await h.news();
    expect(h.steps()).toEqual([]);
  });

  it("does not look without end where the core goes on asking for it", async () => {
    const h = harness();
    h.core.repairs = repairsOf({ checking: true });
    await h.started();
    h.steps();
    await h.news();
    expect(h.steps()).toEqual([]);
  });

  it("looks again when the core comes to need it by itself", async () => {
    const h = harness();
    await h.started();
    h.steps();
    h.core.repairs = repairsOf({ checking: true });
    await h.news();
    expect(h.steps()).toEqual(["suspects", "check a", "check b"]);
  });

  it("shows the lines as they are after the ledger changed", async () => {
    const h = harness();
    await h.started();
    h.core.repairs = repairsOf({ offered: [repairRow()] });
    await h.news();
    expect(h.feed.getSnapshot().repairs?.offered).toHaveLength(1);
  });
});

describe("deciding", () => {
  it("applies by the files read anew, tells what became of it and looks through those sessions again", async () => {
    const h = harness();
    await h.started();
    h.steps();
    const busy: boolean[] = [];
    h.feed.subscribe(() => busy.push(h.feed.getSnapshot().busy));
    await h.feed.apply([pick("a"), pick("a"), pick("b")]);
    expect(h.steps()).toEqual(["apply with a,b", "check a", "check b"]);
    expect(busy).toEqual([true, false, false]);
    expect(h.feed.getSnapshot()).toMatchObject({ last: { did: "apply", outcome: DONE }, copy: "a copy" });
    h.feed.forget();
    expect(h.feed.getSnapshot()).toMatchObject({ last: null, copy: "a copy" });
  });

  it("looks through the session of a decision too, which is named by its number", async () => {
    const h = harness();
    h.core.repairs = repairsOf({ decided: [{ id: 4, decision: "kept", row: repairRow({ session: session("k") }) }] });
    await h.started();
    h.steps();
    await h.feed.apply([{ kind: "decided", id: 4 }]);
    await h.feed.undo([4]);
    expect(h.steps()).toEqual(["apply with ", "check k", "undo 4", "check k"]);
  });

  it("keeps without reading any file first", async () => {
    const h = harness();
    await h.started();
    h.steps();
    await h.feed.keep([offer("a")]);
    expect(h.steps()).toEqual(["keep", "check a"]);
  });

  it.each([
    ["was not carried out", () => Promise.resolve<UsageRepairOutcome>({ kind: "notNow", why: { code: "unheard", trouble: { code: "refused" } } })],
    ["was answered by nobody", () => Promise.reject(new Error("no door"))],
  ])("looks for all of it anew after a decision that %s", async (_, outcome) => {
    const h = harness();
    await h.started();
    h.steps();
    h.core.outcome = outcome;
    // The ledger is in trouble: it is asked once that is over.
    h.core.status = statusOf({ trouble: { code: "refused" } });
    await h.feed.apply([pick("a")]);
    expect(h.steps()).toEqual(["apply with a"]);
    expect(h.feed.getSnapshot()).toMatchObject({ busy: false, last: { did: "apply" }, copy: null });
    h.core.status = statusOf();
    await h.news();
    expect(h.steps()).toEqual(["suspects", "check a", "check b"]);
  });

  it.each<UsageRepairNotNow>([{ code: "noCopy", copy: { code: "unsound" } }, { code: "limited" }])("keeps what it found after a decision stopped by $code", async (why) => {
    const h = harness();
    await h.started();
    h.steps();
    h.core.outcome = () => Promise.resolve({ kind: "notNow", why });
    await h.feed.apply([pick("a")]);
    await h.news();
    expect(h.steps()).toEqual(["apply with a"]);
  });

  it("does nothing more once it is disposed", async () => {
    const h = harness();
    h.feed.start();
    h.feed.dispose();
    await h.load();
    await h.feed.keep([offer("a")]);
    expect(h.steps()).toEqual([]);
  });
});
