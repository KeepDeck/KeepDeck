// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { SessionRecord } from "../../domain/journal";
import type { IndexLookupKey, SessionMention } from "../../ipc/history";
import { useTaskSessions, type TaskSessionReads } from "./useTaskSessions";

interface Ask {
  token: string;
  keys: IndexLookupKey[];
  answer(mentions: SessionMention[]): void;
  refuse(): void;
}
const asks = vi.hoisted((): Ask[] => []);
vi.mock("../../ipc/history", () => ({
  indexMentions: (token: string, keys: IndexLookupKey[]) =>
    new Promise<SessionMention[]>((resolve, reject) => asks.push({ token, keys, answer: resolve, refuse: () => reject(new Error("locked")) })),
}));
vi.mock("../../ipc/log", () => ({ log: { warn: vi.fn() } }));

const record = (sessionId: string, agent = "claude"): SessionRecord => ({ agent, sessionId, cwd: "/repo", boundAt: "2026-12-01T10:00:00Z", state: "closed", endedAt: "2026-12-01T11:00:00Z" });
const mention = (sessionId: string, agent = "claude"): SessionMention => ({ agent, sessionId, reference: `/store/${sessionId}`, title: null, mtime: 1, piece: "" });

let root: Root;
beforeEach(() => {
  asks.length = 0;
  root = createRoot(document.createElement("div"));
});
afterEach(() => act(() => root.unmount()));

function asking() {
  const ensureFresh = vi.fn();
  const index: TaskSessionReads["index"] = { revision: 1, ensureFresh, transcript: async () => ({ entries: [] }) };
  const seen: { now: readonly SessionMention[] } = { now: [] };
  function Probe({ taskId, reads }: { taskId: string | null; reads: TaskSessionReads }) {
    seen.now = useTaskSessions(taskId, reads);
    return null;
  }
  const records = [record("s1"), record("s2")];
  const show = (taskId: string | null, over: Partial<TaskSessionReads["index"]> = {}, of = records) =>
    act(() => root.render(createElement(Probe, { taskId, reads: { records: of, index: { ...index, ...over } } })));
  const land = (at: number, how: (ask: Ask) => void) => act(async () => how(present(asks[at], `ask ${at}`)));
  return { show, land, ensureFresh, found: () => seen.now.map((one) => `${one.agent}:${one.sessionId}`) };
}

describe("the sessions that name the open task", () => {
  it("are asked for once its card opens, of the recorded sessions alone, with the index's need declared", async () => {
    const { show, land, ensureFresh, found } = asking();
    show(null);
    expect([asks.length, ensureFresh.mock.calls.length]).toEqual([0, 0]);
    show("task-1");
    expect(asks.map(({ token, keys }) => [token, keys.map((key) => key.sessionId)])).toEqual([["task-1", ["s1", "s2"]]]);
    expect(ensureFresh).toHaveBeenCalledTimes(1);
    expect(found()).toEqual([]);
    await land(0, (ask) => ask.answer([mention("s2")]));
    expect(found()).toEqual(["claude:s2"]);
    // From one open card to the next: the next declares its own need.
    show("task-2");
    expect(ensureFresh).toHaveBeenCalledTimes(2);
  });

  it("are asked for again as the index changes, what was found staying up meanwhile", async () => {
    const { show, land, found } = asking();
    show("task-1");
    await land(0, (ask) => ask.answer([mention("s1")]));
    show("task-1", { revision: 2 });
    expect(asks).toHaveLength(2);
    expect(found()).toEqual(["claude:s1"]);
    await land(1, (ask) => ask.answer([mention("s1"), mention("s2")]));
    expect(found()).toEqual(["claude:s1", "claude:s2"]);
  });

  it("are never another card's: an answer that comes late is thrown away", async () => {
    const { show, land, found } = asking();
    show("task-1");
    show("task-2");
    await land(0, (ask) => ask.answer([mention("s1")]));
    expect(found()).toEqual([]);
    await land(1, (ask) => ask.answer([mention("s2")]));
    expect(found()).toEqual(["claude:s2"]);
    show("task-3");
    expect(found()).toEqual([]);
  });

  it("are none when the index refuses, and are not asked for where none is recorded", async () => {
    const { show, land, found } = asking();
    show("task-1", {}, []);
    expect(asks).toEqual([]);
    show("task-1");
    await land(0, (ask) => ask.answer([mention("s1")]));
    show("task-1", { revision: 2 });
    await land(1, (ask) => ask.refuse());
    expect(found()).toEqual([]);
  });

  it("are asked for by the store that keeps them, and found under the agent that ran them", async () => {
    const { show, land, found } = asking();
    show("task-1", { storeId: (agent) => (agent === "claude-work" ? "claude" : agent) }, [record("s1", "claude-work")]);
    expect(asks[0]?.keys).toEqual([{ agent: "claude", sessionId: "s1" }]);
    await land(0, (ask) => ask.answer([mention("s1")]));
    expect(found()).toEqual(["claude-work:s1"]);
  });
});
