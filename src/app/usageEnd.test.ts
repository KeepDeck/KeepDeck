import { afterEach, describe, expect, it, vi } from "vitest";
import type { AgentUsage, UsageCall, UsageProof } from "@keepdeck/plugin-api";
import type { UsageEndRead } from "../ipc/generated/usage/UsageEndRead";
import type { EndRead, TailArming } from "../ipc/usage";

/** What the app reads out of each file; one it does not know is gone. */
const disk = vi.hoisted(() => ({ files: new Map<string, unknown>(), read: [] as unknown[] }));
vi.mock("../ipc/usage", () => ({
  readSessionEnd(tail: TailArming) {
    disk.read.push(tail);
    const found = disk.files.get(tail.path) ?? { ended: "gone", reports: [] };
    return found instanceof Error ? Promise.reject(found) : Promise.resolve(found);
  },
}));
vi.mock("../ipc/log", () => ({ log: { warn: vi.fn() } }));
import { createEndReader, type AgentReading, type EndAsk } from "./usageEnd";

const call = (id: string, at = 5): UsageCall => ({ id, at, provider: "p", model: "m", tokens: { input: 0, cacheRead: 0, cacheWrite: 0, output: 1 } });
/** A file whose records are the calls and the names of others. */
const file = (ended: EndRead["ended"], ...records: string[]): EndRead => ({ ended, reports: records.map((record) => ({ record, sourceAt: 5, catchUp: true })) });

const watches = [{ match: [{ key: "type" }], keep: ["type"], lane: "calls" as const }];
const usage: AgentUsage = {
  normalize: (report, at) => {
    const record = String(Reflect.get(Object(report), "record"));
    return { account: null, pane: null, ...(record.startsWith("see ") ? { links: [record.slice(4)] } : { calls: [call(record, at)] }) };
  },
  tail: { watches, siblings: (path) => `${path}.d`, locate: (id) => (id === "lost" ? Promise.resolve(null) : id === "hidden" ? Promise.reject(new Error("EACCES")) : Promise.resolve(`/${id}`)) },
};
const ask = (id: string, file: string | null = `/${id}`): EndAsk => ({ kind: "readEnd", attempt: 1, session: { agent: "a", id }, file, from: 3 });
const reader = (declared: AgentUsage | undefined = usage) => createEndReader((agent): ReturnType<AgentReading> => (agent === "a" ? { usage: declared, status: undefined } : null));
const read = (whole: boolean, ...calls: string[]): UsageEndRead => ({ kind: "read", calls: calls.map((id) => call(id)), whole });
const NO_FILE: UsageEndRead = { kind: "noFile" };

afterEach(() => {
  disk.files.clear();
  disk.read.length = 0;
});

describe("the end of a session's file", () => {
  it("is what a tail would read there, from when it is asked", async () => {
    disk.files.set("/s", file("whole", "one", "two"));
    expect(await reader()(ask("s"))).toEqual(read(true, "one", "two"));
    expect(disk.read).toEqual([{ path: "/s", agent: "a", session: "s", since: 3, watches, siblings: "/s.d" }]);
  });

  it("tells what is gone from what cannot be read", async () => {
    expect(await reader()(ask("s"))).toEqual(NO_FILE);
    disk.files.set("/s", file("gone", "of a subagent"));
    expect(await reader()(ask("s"))).toEqual(read(true, "of a subagent"));
    disk.files.set("/s", file("failed", "one"));
    expect(await reader()(ask("s"))).toEqual(read(false, "one"));
    disk.files.set("/s", file("failed"));
    expect(await reader()(ask("s"))).toEqual(read(false));
  });

  it("is not known of an agent that is not there, and there is none of one with no way to a file", async () => {
    disk.files.set("/s", file("whole", "one"));
    expect(await reader()({ ...ask("s"), session: { agent: "off", id: "s" } })).toEqual(read(false));
    expect(await reader()(ask("s", null))).toEqual(NO_FILE);
    expect(await reader(undefined)(ask("s", null))).toEqual(NO_FILE);
    const { tail: _, ...untailed } = usage;
    expect(await reader(untailed)(ask("s"))).toEqual(read(false));
  });

  it("has what is in every store the session names, each once, and those that they name", async () => {
    disk.files.set("/s", file("whole", "one", "see child", "see child", "see lost"));
    disk.files.set("/child", file("whole", "two", "see grandchild", "see s"));
    disk.files.set("/grandchild", file("gone"));
    expect(await reader()(ask("s"))).toEqual(read(true, "one", "two"));
    disk.files.set("/s", file("whole", "one", "see child"));
    for (const broken of [file("failed", "two"), new Error("no door")]) {
      disk.files.set("/child", broken);
      expect(await reader()(ask("s"))).toEqual(broken instanceof Error ? read(false, "one") : read(false, "one", "two"));
    }
    disk.files.set("/s", file("whole", "one", "see hidden"));
    expect(await reader()(ask("s"))).toEqual(read(false, "one"));
  });

  describe("where nobody knows the file any more", () => {
    const found = (complete: boolean, paths: Record<string, string[]>) => vi.fn(() => Promise.resolve({ bySession: new Map(Object.entries(paths)), complete }));
    const proving = (files: UsageProof["files"]): AgentUsage => ({ ...usage, proof: { watches: [], read: () => [], files } });

    it("is looked for by the session, once for all of them", async () => {
      const files = found(true, { s: ["/s", "/s-2"], t: ["/t"] });
      const end = reader(proving(files));
      disk.files.set("/s", file("whole", "one"));
      disk.files.set("/s-2", file("whole", "two"));
      disk.files.set("/t", file("failed"));
      expect(await end(ask("s", null))).toEqual(read(true, "one", "two"));
      expect(await end(ask("t", null))).toEqual(read(false));
      expect(await end(ask("gone", null))).toEqual(NO_FILE);
      expect(files).toHaveBeenCalledTimes(1);
    });

    it("is not gone while a folder could not be listed", async () => {
      disk.files.set("/s", file("whole", "one"));
      const end = reader(proving(found(false, { s: ["/s"] })));
      expect(await end(ask("s", null))).toEqual(read(true, "one"));
      expect(await end(ask("t", null))).toEqual(read(false));
      expect(await reader(proving(() => Promise.reject(new Error("gone"))))(ask("s", null))).toEqual(read(false));
    });
  });
});
