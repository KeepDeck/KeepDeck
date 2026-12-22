import { afterEach, describe, expect, it, vi } from "vitest";
import type { UsageRepairOutcome } from "../ipc/generated/usage/UsageRepairOutcome";
import type { UsageRepairPick } from "../ipc/generated/usage/UsageRepairPick";
import type { UsageRepairs } from "../ipc/generated/usage/UsageRepairs";
import type { UsageSession } from "../ipc/generated/usage/UsageSession";
import type { UsageSessionFile } from "../ipc/generated/usage/UsageSessionFile";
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
  };
  const heard = new Set<() => void>();
  const subscribe = (listener: () => void) => {
    heard.add(listener);
    return () => heard.delete(listener);
  };
  const file = (id: string): UsageSessionFile => ({ rows: [{ kind: "start", at: 1, name: id }] });
  const names = (files: readonly UsageSessionFile[]) => files.flatMap(({ rows }) => rows.map((row) => (row.kind === "start" ? row.name : row.kind))).join("+") || "nothing";
  const feed = createUsageRepairFeed({
    ledger: { repairs: () => core.repairs, subscribe },
    async files({ id }) {
      steps.push(`read ${id}`);
      if (id === core.broken) throw new Error("gone");
      return [file(id)];
    },
    doors: {
      apply(_picks, files) {
        steps.push(`apply with ${files.map(({ session: { id }, files }) => `${id}: ${names(files)}`).join()}`);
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
    tells(repairs: UsageRepairs) {
      core.repairs = repairs;
      for (const listener of [...heard]) listener();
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

describe("deciding", () => {
  it("applies by the files read anew, each session's once, and tells what became of it", async () => {
    const h = harness();
    h.feed.start();
    const busy: boolean[] = [];
    h.feed.subscribe(() => busy.push(h.feed.getSnapshot().busy));
    await h.feed.apply([pick("a"), pick("a"), pick("b"), { kind: "decided", id: 4 }]);
    expect(h.steps()).toEqual(["read a", "read b", "apply with a: a,b: b"]);
    expect(busy).toEqual([true, false]);
    expect(h.feed.getSnapshot()).toMatchObject({ last: { did: "apply", outcome: DONE }, copy: "a copy" });
    h.feed.forget();
    expect(h.feed.getSnapshot()).toMatchObject({ last: null, copy: "a copy" });
  });

  it("applies with nothing of a session whose files cannot be read: they prove nothing", async () => {
    const h = harness();
    h.feed.start();
    h.core.broken = "a";
    await h.feed.apply([pick("a"), pick("b")]);
    expect(h.steps()).toEqual(["read a", "read b", "apply with a: nothing,b: b"]);
  });

  it("decides nothing any more once it is disposed", async () => {
    const h = harness();
    h.feed.start();
    h.feed.dispose();
    await h.feed.keep([offer("a")]);
    expect(h.steps()).toEqual([]);
  });

  it("keeps and undoes without reading any file", async () => {
    const h = harness();
    h.feed.start();
    await h.feed.keep([offer("a")]);
    await h.feed.undo([4]);
    expect(h.steps()).toEqual(["keep", "undo 4"]);
  });

  it.each([
    ["was not carried out", () => Promise.resolve<UsageRepairOutcome>({ kind: "notNow", why: { code: "limited" } }), { kind: "notNow" }],
    ["was answered by nobody", () => Promise.reject(new Error("no door")), null],
  ])("says of a decision that it %s, and goes on", async (_, outcome, told) => {
    const h = harness();
    h.feed.start();
    h.core.outcome = outcome;
    await h.feed.apply([pick("a")]);
    const { busy, last, copy } = h.feed.getSnapshot();
    expect({ busy, did: last?.did, copy }).toEqual({ busy: false, did: "apply", copy: null });
    if (told === null) expect(last?.outcome).toBeNull();
    else expect(last?.outcome).toMatchObject(told);
    h.steps();
    await h.feed.undo([4]);
    expect(h.steps()).toEqual(["undo 4"]);
  });
});
