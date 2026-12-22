import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const log = vi.hoisted(() => ({ warn: vi.fn() }));
vi.mock("../ipc/log", () => ({ log }));
import { createReportTimes } from "./reportTimes";

const NOON = Date.UTC(2026, 11, 22, 12);
const [MINUTE, DAY] = [60_000, 86_400_000];

describe("when agents reported", () => {
  let told: number[][];
  let fails: boolean;
  let times: ReturnType<typeof createReportTimes>;

  beforeEach(() => {
    vi.useFakeTimers({ now: NOON });
    [told, fails] = [[], false];
    times = createReportTimes(async (at) => {
      if (fails) throw new Error("no door");
      told.push([...at]);
    });
  });
  afterEach(() => {
    times.dispose();
    vi.useRealTimers();
  });
  const pass = (ms: number) => vi.advanceTimersByTimeAsync(ms);

  it("is told at once, and what follows together ten seconds later", async () => {
    times.heard(NOON);
    await pass(0);
    expect(told).toEqual([[NOON]]);
    times.heard(NOON + 20 * MINUTE);
    times.heard(NOON + 40 * MINUTE);
    await pass(9_000);
    expect(told).toHaveLength(1);
    await pass(1_000);
    expect(told[1]).toEqual([NOON + 20 * MINUTE, NOON + 40 * MINUTE]);
    await pass(MINUTE);
    expect(told, "and nothing when none came").toHaveLength(2);
  });

  it("is one instant of each quarter hour, and none of the days between is lost", async () => {
    times.heard(NOON);
    await pass(0);
    const days = [NOON - 3 * DAY, NOON - 2 * DAY, NOON];
    for (const day of days) for (let minute = 0; minute < 15; minute += 1) times.heard(day + minute * MINUTE);
    await pass(10_000);
    expect(told[1]?.map((at) => Math.floor(at / DAY))).toEqual(days.map((day) => Math.floor(day / DAY)));
  });

  it("is no time that is no number, which would take the others with it", async () => {
    times.heard(Number.NaN);
    times.heard(Number.POSITIVE_INFINITY);
    times.heard(NOON);
    await pass(0);
    expect(told).toEqual([[NOON]]);
  });

  it("goes with the next ones when it could not be told", async () => {
    fails = true;
    times.heard(NOON - DAY);
    await pass(0);
    expect(log.warn).toHaveBeenCalled();
    fails = false;
    times.heard(NOON);
    await pass(10_000);
    expect(told).toEqual([[NOON - DAY, NOON]]);
  });
});
