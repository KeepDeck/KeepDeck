import { describe, expect, it } from "vitest";
import { movedItselfTo, scrolledTo, SPARE_ROWS, spareRowsAt, type ScrollRun } from "./spareRows";

const ROW = 50;
/** A scroll heard every 16 ms, `step` pixels at a time. */
const run = (step: number, steps: number, from: ScrollRun | null = null): ScrollRun => {
  let now = from ?? scrolledTo(null, 0, 0, ROW);
  for (let i = 0; i < steps; i++) now = scrolledTo(now, now.top + step, now.at + 16, ROW);
  return now;
};

describe("spareRowsAt", () => {
  it("keeps six at rest and in a slow scroll, more with speed, twenty at most", () => {
    expect(spareRowsAt(0)).toBe(6);
    expect(spareRowsAt(0.1)).toBe(6);
    expect(spareRowsAt(0.3)).toBe(12);
    expect(spareRowsAt(0.5)).toBe(20);
    expect(spareRowsAt(50)).toBe(20);
  });
});

describe("a scroll run", () => {
  it("asks for the rows its speed needs, whichever way it goes", () => {
    expect(run(20, 5).spare).toBe(SPARE_ROWS);
    // 14 and 24 pixels a millisecond, a hard fling and the hardest.
    expect(run(14 * 16, 5).spare).toBe(12);
    expect(run(-14 * 16, 5).spare).toBe(12);
    expect(run(24 * 16, 5).spare).toBe(20);
  });

  it("keeps what it asked for while it slows down", () => {
    expect(run(20, 5, run(24 * 16, 5)).spare).toBe(20);
  });

  it("takes one jump for no speed at all", () => {
    expect(scrolledTo(null, 90_000, 0, ROW).spare).toBe(SPARE_ROWS);
    // Nor a jump long after the last scroll.
    expect(scrolledTo(run(24 * 16, 5), 90_000, 5_000, ROW).spare).toBe(SPARE_ROWS);
  });

  it("does not count how far the list moved itself", () => {
    const slow = run(20, 5);
    const moved = movedItselfTo(slow, slow.top + 9_000);
    const next = scrolledTo(moved, slow.top + 9_020, slow.at + 16, ROW);
    expect(next.spare).toBe(SPARE_ROWS);
    expect(movedItselfTo(null, 9_000)).toBeNull();
  });

  it("reads nothing from two steps at one moment", () => {
    const now = run(20, 1);
    expect(scrolledTo(now, now.top + 500, now.at, ROW)).toEqual(now);
  });
});
