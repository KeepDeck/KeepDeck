import { describe, expect, it, vi } from "vitest";
import type { UsageEndRead } from "../ipc/generated/usage/UsageEndRead";
import type { UsageSessionFile } from "../ipc/generated/usage/UsageSessionFile";
import type { UsageAsk } from "../ipc/usageStatus";

vi.mock("../ipc/log", () => ({ log: { warn: vi.fn() } }));
import { createUsageReadings } from "./usageReadings";

const session = (id: string) => ({ agent: "claude", id });
const end = (attempt: number, id: string): UsageAsk => ({ kind: "readEnd", attempt, session: session(id), file: null, from: 0 });
const files = (attempt: number, id: string): UsageAsk => ({ kind: "readFiles", attempt, session: session(id) });
const settled = () => new Promise((resolve) => setTimeout(resolve, 0));

/** The readings over a core the case speaks for, with every step they took. */
function harness() {
  const steps: string[] = [];
  const core = {
    /** Whose files cannot be read. */
    broken: null as string | null,
    /** They are read only once this settles. */
    slow: Promise.resolve(),
    /** What was found does not get through. */
    refuses: false,
  };
  const askers = new Set<(ask: UsageAsk) => void>();
  let load: () => void = () => {};
  const loaded = new Promise<void>((resolve) => (load = resolve));
  const read = async (id: string) => {
    steps.push(`read ${id}`);
    await core.slow;
    if (id === core.broken) throw new Error("gone");
  };
  const heard = (what: string, isFound: boolean) => {
    steps.push(what);
    return core.refuses && isFound ? Promise.reject(new Error("no door")) : Promise.resolve();
  };
  const readings = createUsageReadings({
    onAsk(listener) {
      askers.add(listener);
      return () => askers.delete(listener);
    },
    agentsLoaded: () => loaded,
    files: ({ id }) => read(id).then((): UsageSessionFile[] => [{ rows: [{ kind: "start", at: 1, name: id }] }]),
    end: ({ session: { id } }) => read(id).then((): UsageEndRead => ({ kind: "read", calls: [], whole: true })),
    doors: {
      pageReads: () => heard(askers.size > 0 ? "can read" : "can read, and does not hear", false),
      filesRead: (attempt, found) => heard(`${attempt}: ${found.length} files`, found.length > 0),
      endRead: (attempt, answer) => heard(`${attempt}: ${answer.kind === "noFile" ? "no file" : answer.whole ? "whole" : "not whole"}`, answer.kind === "noFile" || answer.whole),
    },
  });
  return {
    readings,
    core,
    async ask(...asks: UsageAsk[]) {
      for (const ask of asks) for (const listener of [...askers]) listener(ask);
      await settled();
    },
    /** The steps since the last time this was asked. */
    steps: () => steps.splice(0),
    async loads() {
      load();
      await settled();
    },
    async started() {
      readings.start();
      load();
      await settled();
      steps.splice(0);
    },
  };
}

describe("reading the files the core asks for", () => {
  it("begins once the agents are there, who say how they are read, and says so then", async () => {
    const h = harness();
    h.readings.start();
    await h.ask(end(1, "a"));
    expect(h.steps()).toEqual([]);
    await h.loads();
    expect(h.steps()).toEqual(["can read"]);
    await h.ask(end(2, "a"), files(3, "b"));
    expect(h.steps()).toEqual(["read a", "2: whole", "read b", "3: 1 files"]);
  });

  it("answers whatever happens, and never that nothing is there where it does not know", async () => {
    const h = harness();
    await h.started();
    h.core.broken = "a";
    await h.ask(end(1, "a"), files(2, "a"));
    expect(h.steps()).toEqual(["read a", "1: not whole", "read a", "2: 0 files"]);
    h.core.refuses = true;
    await h.ask(end(3, "b"), files(4, "b"));
    expect(h.steps()).toEqual(["read b", "3: whole", "3: not whole", "read b", "4: 1 files", "4: 0 files"]);
  });

  it("reads one after the other", async () => {
    const h = harness();
    await h.started();
    let read: () => void = () => {};
    h.core.slow = new Promise((resolve) => (read = resolve));
    await h.ask(end(1, "a"), files(2, "b"));
    expect(h.steps()).toEqual(["read a"]);
    read();
    await settled();
    expect(h.steps()).toEqual(["1: whole", "read b", "2: 1 files"]);
  });

  it("leaves to others what is not to be read", async () => {
    const h = harness();
    await h.started();
    await h.ask({ kind: "won", attempt: 1, awards: [] }, end(2, "a"));
    expect(h.steps()).toEqual(["read a", "2: whole"]);
  });

  it("answers nothing once it is disposed", async () => {
    const h = harness();
    await h.started();
    let read: () => void = () => {};
    h.core.slow = new Promise((resolve) => (read = resolve));
    await h.ask(end(1, "a"), end(2, "b"));
    h.readings.dispose();
    read();
    await settled();
    expect(h.steps()).toEqual(["read a"]);

    const early = harness();
    early.readings.start();
    early.readings.dispose();
    await early.loads();
    await early.ask(end(1, "a"));
    expect(early.steps()).toEqual([]);
  });
});
