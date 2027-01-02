import { describe, expect, it, vi } from "vitest";
import { createSavedDeckReporter, SAVED_RETRY_MS } from "./savedDeck";

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

function rig() {
  const reported: number[] = [];
  let failNext = 0;
  let timer: { fn: () => void; ms: number } | null = null;
  const reporter = createSavedDeckReporter({
    report: async (revision) => {
      if (failNext > 0) {
        failNext -= 1;
        throw new Error("no channel");
      }
      reported.push(revision);
    },
    warn: vi.fn(),
    schedule: (fn, ms) => {
      timer = { fn, ms };
      return () => {
        timer = null;
      };
    },
  });
  return {
    reporter,
    reported,
    failNext: (n: number) => (failNext = n),
    fire: () => {
      const due = timer;
      timer = null;
      due?.fn();
    },
    timer: () => timer,
  };
}

describe("the saved deck's report to the lifecycle", () => {
  it("reports every save", async () => {
    const r = rig();
    const observed: (number | null)[] = [];
    r.reporter.subscribe(() => observed.push(r.reporter.revision()));
    const released = vi.fn();
    const stop = r.reporter.subscribe(released);
    r.reporter.saved(3);
    stop();
    expect(observed).toEqual([]);
    await Promise.resolve();
    r.reporter.saved(5);
    expect(r.reporter.revision()).toBe(5);
    expect(observed).toEqual([3]);
    await settle();
    expect(r.reported).toEqual([3, 5]);
    expect(observed).toEqual([3, 5]);
    expect(released).not.toHaveBeenCalled();
  });

  it("sends a failed report again, and drops the retry once a newer save says more", async () => {
    const r = rig();
    r.failNext(1);
    r.reporter.saved(4);
    await settle();
    expect(r.reported).toEqual([]);
    expect(r.timer()?.ms).toBe(SAVED_RETRY_MS);
    r.fire();
    await settle();
    expect(r.reported).toEqual([4]);

    r.failNext(1);
    r.reporter.saved(5);
    r.reporter.saved(6);
    await settle();
    expect(r.timer()).toBeNull();
    expect(r.reported).toEqual([4, 6]);
  });

  it("sends nothing once disposed", async () => {
    const r = rig();
    r.failNext(1);
    r.reporter.saved(2);
    await settle();
    r.reporter.dispose();
    expect(r.timer()).toBeNull();
    r.reporter.saved(3);
    await settle();
    expect(r.reported).toEqual([]);
  });
});
