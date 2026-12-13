import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { keepSubscribed, RESUBSCRIBE_MS } from "./keptSubscription";

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
});

describe("a kept subscription", () => {
  it("subscribes once at once, and no more once it is made", async () => {
    const subscribe = vi.fn(() => Promise.resolve());
    keepSubscribed(subscribe, () => {});
    expect(subscribe).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(RESUBSCRIBE_MS * 3);
    expect(subscribe).toHaveBeenCalledTimes(1);
  });

  it("tells each failure and subscribes again a while after it, until one is made", async () => {
    const subscribe = vi.fn(() => Promise.resolve());
    subscribe.mockRejectedValueOnce(new Error("no app")).mockRejectedValueOnce(new Error("still none"));
    const failed = vi.fn();
    keepSubscribed(subscribe, failed);
    await vi.advanceTimersByTimeAsync(0);
    expect(failed).toHaveBeenCalledWith(new Error("no app"));

    await vi.advanceTimersByTimeAsync(RESUBSCRIBE_MS - 1);
    expect(subscribe, "not before the wait is out").toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(subscribe).toHaveBeenCalledTimes(2);
    expect(failed).toHaveBeenLastCalledWith(new Error("still none"));

    await vi.advanceTimersByTimeAsync(RESUBSCRIBE_MS);
    expect(subscribe).toHaveBeenCalledTimes(3);
    await vi.advanceTimersByTimeAsync(RESUBSCRIBE_MS * 3);
    expect(subscribe, "the third was made").toHaveBeenCalledTimes(3);
    expect(failed).toHaveBeenCalledTimes(2);
  });

  it("subscribes no more once stopped: neither the wait out nor a failure after the stop", async () => {
    const waiting = vi.fn(() => Promise.reject(new Error("no app")));
    const stopWaiting = keepSubscribed(waiting, () => {});
    await vi.advanceTimersByTimeAsync(0);
    stopWaiting();
    await vi.advanceTimersByTimeAsync(RESUBSCRIBE_MS * 3);
    expect(waiting).toHaveBeenCalledTimes(1);

    let fail: (error: unknown) => void = () => {};
    const pending = vi.fn(() => new Promise<void>((_, reject) => (fail = reject)));
    const stopPending = keepSubscribed(pending, () => {});
    stopPending();
    fail(new Error("no app"));
    await vi.advanceTimersByTimeAsync(RESUBSCRIBE_MS * 3);
    expect(pending).toHaveBeenCalledTimes(1);
  });
});
