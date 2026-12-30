import { packThemed } from "./packed";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { isHighlightRequest } from "./protocol";

/** A stand-in for the inline worker: records what the client posts and lets
 * the test answer — the engine itself has its own suite (engine.test.ts). */
class FakeWorker extends EventTarget {
  static spawned: FakeWorker[] = [];
  posted: unknown[] = [];
  terminated = false;
  constructor() {
    super();
    FakeWorker.spawned.push(this);
  }
  postMessage(message: unknown): void {
    this.posted.push(message);
  }
  terminate(): void {
    this.terminated = true;
  }
  reply(data: unknown): void {
    this.dispatchEvent(new MessageEvent("message", { data }));
  }
  fail(message: string): void {
    const event = new Event("error");
    Object.defineProperty(event, "message", { value: message });
    this.dispatchEvent(event);
  }
}

vi.mock("./worker?worker&inline", () => ({ default: FakeWorker }));

/** A fresh client per test: the worker and what waits on it are module state. */
async function load() {
  vi.resetModules();
  const kit = await import("./highlighter");
  return { ...kit, requestDocument: (text: string, lang: string) => kit.scheduleHighlight(text, lang).result };
}

/** The id of the last tokenize `worker` was asked. */
function lastTokenizeId(worker: FakeWorker): number {
  const requests = worker.posted.filter(isHighlightRequest);
  const request = requests[requests.length - 1];
  if (request?.kind !== "tokenize") throw new Error("no tokenize was posted");
  return request.id;
}

function only(): FakeWorker {
  expect(FakeWorker.spawned).toHaveLength(1);
  return FakeWorker.spawned[0];
}

describe("the highlight client", () => {
  beforeEach(() => {
    FakeWorker.spawned = [];
    vi.stubGlobal("Worker", FakeWorker);
  });
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("keeps queued work local and advances after an engine error", async () => {
    const { requestDocument } = await load();
    const first = requestDocument("a", "typescript");
    const second = requestDocument("b", "rust");
    const worker = only();
    expect(worker.posted).toEqual([{ kind: "tokenize", id: 0, text: "a", lang: "typescript" }]);
    worker.reply({ id: 1, lines: null });
    worker.reply({ id: 0, error: "invalid input" });
    await expect(first).rejects.toThrow("invalid input");
    expect(worker.posted[1]).toEqual({ kind: "tokenize", id: 1, text: "b", lang: "rust" });
    worker.reply({ id: 1, lines: packThemed("b", [[{ content: "b", color: "#fff" }]]) });
    expect((await second)?.line(0)).toEqual([{ text: "b", color: "#fff" }]);
  });

  it("advances the same worker's queue when deeply nested JSON stays plain", async () => {
    const { requestDocument } = await load();
    const { serve } = await import("./serve");
    const deep = requestDocument("[\n".repeat(2000) + "0" + "\n]".repeat(2000), "json");
    const next = requestDocument("true", "json");
    const worker = only();
    expect(worker.posted).toHaveLength(1);
    serve(worker.posted[0], (reply) => worker.reply(reply));
    await expect(deep).resolves.toBeNull();
    expect(worker.posted).toHaveLength(2);
    serve(worker.posted[1], (reply) => worker.reply(reply));
    expect((await next)?.line(0)[0]).toMatchObject({ text: "true", color: expect.any(String) });
  });

  it("drops a malformed payload without stalling the next request", async () => {
    const { requestDocument } = await load();
    const request = requestDocument("a", "typescript");
    const worker = only();
    const next = requestDocument("b", "typescript");
    worker.reply("noise");
    worker.reply({ id: 0, lines: { version: 0 } });
    await expect(request).resolves.toBeNull();
    worker.reply({ id: 1, lines: packThemed("wrong", []) });
    await expect(next).resolves.toBeNull();
  });

  it("drops a failed worker with everything waiting on it, and spawns a fresh one next time", async () => {
    const { requestDocument } = await load();
    const waiting = requestDocument("a", "typescript");
    const queued = requestDocument("queued", "typescript");
    const failed = only();
    failed.fail("out of memory");
    await expect(waiting).rejects.toThrow("highlight worker failed: out of memory");
    await expect(queued).rejects.toThrow("out of memory");
    expect(failed.terminated).toBe(true);

    const next = requestDocument("b", "typescript");
    expect(FakeWorker.spawned).toHaveLength(2);
    failed.reply({ id: 2, lines: null });
    FakeWorker.spawned[1].reply({ id: 2, lines: packThemed("b", [[{ content: "b" }]]) });
    expect((await next)?.line(0)).toEqual([{ text: "b" }]);
  });

  it("drops a worker that leaves a request unanswered past the deadline", async () => {
    vi.useFakeTimers();
    try {
      const { requestDocument, REPLY_DEADLINE_MS } = await load();
      const stuck = requestDocument("a", "typescript");
      const settled = expect(stuck).rejects.toThrow("no answer in 30s");
      await vi.advanceTimersByTimeAsync(REPLY_DEADLINE_MS);
      await settled;
      expect(only().terminated).toBe(true);
      void requestDocument("b", "typescript");
      expect(FakeWorker.spawned).toHaveLength(2);
    } finally {
      vi.useRealTimers();
    }
  });

  it("an answer in time clears its deadline", async () => {
    vi.useFakeTimers();
    try {
      const { requestDocument, REPLY_DEADLINE_MS } = await load();
      const answered = requestDocument("a", "typescript");
      only().reply({ id: 0, lines: null });
      await expect(answered).resolves.toBeNull();
      await vi.advanceTimersByTimeAsync(REPLY_DEADLINE_MS * 2);
      expect(only().terminated).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });

  it("gives up after failures in a row, and an answer between them resets the count", async () => {
    const { requestDocument, MAX_FAILURES } = await load();
    // Two failures, then an answer, then MAX_FAILURES - 1 more: still alive.
    for (let i = 0; i < MAX_FAILURES - 1; i++) {
      const request = requestDocument("a", "typescript");
      FakeWorker.spawned[FakeWorker.spawned.length - 1].fail("boom");
      await expect(request).rejects.toThrow("boom");
    }
    const answered = requestDocument("ok", "typescript");
    const live = FakeWorker.spawned[FakeWorker.spawned.length - 1];
    live.reply({ id: lastTokenizeId(live), lines: null });
    await expect(answered).resolves.toBeNull();
    for (let i = 0; i < MAX_FAILURES; i++) {
      const request = requestDocument("a", "typescript");
      FakeWorker.spawned[FakeWorker.spawned.length - 1].fail("boom");
      await expect(request).rejects.toThrow("boom");
    }
    // Now off for the session: plain, and no worker spawned.
    const spawned = FakeWorker.spawned.length;
    await expect(requestDocument("a", "typescript")).resolves.toBeNull();
    expect(FakeWorker.spawned).toHaveLength(spawned);
  });

  it("skips abandoned files and finishes shared visible work before more warm-ups", async () => {
    const { warmLanguage } = await load();
    const { acquireHighlight } = await import("./highlightCache");
    warmLanguage(null);
    warmLanguage("cpp");
    const old = acquireHighlight("old", "rust");
    const left = acquireHighlight("shown", "rust");
    const right = acquireHighlight("shown", "rust");
    old.release();
    left.release();
    await Promise.resolve();
    const reopened = acquireHighlight("old", "rust");
    expect(reopened.result).not.toBe(old.result);
    reopened.release();
    await Promise.resolve();
    const worker = only();
    worker.reply({ id: 0, lines: null });
    expect(worker.posted).toEqual([
      { kind: "warm", id: 0, lang: null },
      { kind: "tokenize", id: 3, text: "shown", lang: "rust" },
    ]);
    await expect(old.result).resolves.toBeNull();
    worker.reply({ id: 3, lines: packThemed("shown", [[{ content: "shown" }]]) });
    expect((await right.result)?.line(0)).toEqual([{ text: "shown" }]);
    expect(worker.posted[2]).toEqual({ kind: "warm", id: 1, lang: "cpp" });
    worker.reply({ id: 1, lines: null });
    right.release();
  });

  it("renders plain where there is no worker to ask", async () => {
    vi.stubGlobal("Worker", undefined);
    const { requestDocument, warmLanguage } = await load();
    await expect(requestDocument("a", "typescript")).resolves.toBeNull();
    warmLanguage("cpp");
    expect(FakeWorker.spawned).toEqual([]);
  });
});
