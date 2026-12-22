import { describe, expect, it, vi } from "vitest";
import type { LimitsTold } from "../ipc/generated/limits/LimitsTold";
import { limitsStanding } from "../presentation/usage/limits.testSupport";

vi.mock("../ipc/log", () => ({ log: { error: vi.fn() } }));
import { log } from "../ipc/log";
import { createLimitsFeed } from "./limitsFeed";

/** A feed and the core's end of its channel. */
function heard() {
  const tell: { now: (told: LimitsTold) => void } = { now: () => { throw new Error("not heard yet"); } };
  const hear = vi.fn(async (onTold: (told: LimitsTold) => void) => { tell.now = onTold; });
  return { feed: createLimitsFeed(hear), hear, tell: (told: LimitsTold) => tell.now(told) };
}

describe("the limits' feed", () => {
  it("knows nothing until told, then holds the last standing and tells its listeners", async () => {
    const { feed, tell } = heard();
    const listener = vi.fn();
    const stop = feed.subscribe(listener);
    await feed.start();
    expect(feed.getSnapshot()).toBeNull();
    const [first, second] = [limitsStanding([], 1, 1), limitsStanding([], 2, 2)];
    tell({ kind: "standing", standing: first });
    tell({ kind: "standing", standing: second });
    expect(feed.getSnapshot()).toBe(second);
    expect(listener).toHaveBeenCalledTimes(2);
    stop();
    tell({ kind: "standing", standing: null });
    expect(feed.getSnapshot()).toBeNull();
    expect(listener).toHaveBeenCalledTimes(2);
  });

  it("passes what the page is asked for to those who do it, and holds none of it", async () => {
    const { feed, tell } = heard();
    const [listener, asked] = [vi.fn(), vi.fn()];
    feed.subscribe(listener);
    const stop = feed.onAsk(asked);
    await feed.start();
    const ask = { kind: "read", attempt: 7, agent: "kimi" } as const;
    tell(ask);
    expect(asked.mock.calls).toEqual([[ask]]);
    expect(listener).not.toHaveBeenCalled();
    stop();
    tell(ask);
    expect(asked).toHaveBeenCalledTimes(1);
  });

  it("is heard once in a page's life, however often it is started", async () => {
    const { feed, hear } = heard();
    await Promise.all([feed.start(), feed.start()]);
    expect(hear).toHaveBeenCalledTimes(1);
  });

  it("says that the limits cannot be heard, and starts all the same", async () => {
    const feed = createLimitsFeed(() => Promise.reject(new Error("no door")));
    await feed.start();
    expect(vi.mocked(log.error)).toHaveBeenCalledWith("web:limits", expect.stringContaining("no door"));
    expect(feed.getSnapshot()).toBeNull();
  });
});
