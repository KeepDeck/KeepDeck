import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { HOUR, LIMITS_NOW as NOW, MINUTE, windowStanding } from "./limits.testSupport";
import { burnPlot } from "./burnPlot";

/** Forty minutes of readings that end now, `step` percent apart. */
const climb = (last: number, step: number) =>
  [4, 3, 2, 1, 0].map((ago) => ({ at: NOW - ago * 10 * MINUTE, usedPct: last - ago * step }));

const doomed = windowStanding({
  usedPct: 62,
  observed: climb(62, 3),
  forecast: { kind: "out", outAt: NOW + 2 * HOUR, urgency: "warn" },
  paceEnds: { at: NOW + 2 * HOUR, usedPct: 100 },
});

describe("burnPlot", () => {
  it("fills the plot from the first reading to where the pace meets the limit", () => {
    const plot = present(burnPlot(doomed, NOW), "the doomed window's plot");
    expect(plot.observed[0]).toMatchObject({ x: 0, y: 0.5, usedPct: 50 });
    expect(plot.out).toEqual({ x: 1, y: 1, level: "warn" });
    const [from, to] = present(plot.projected, "the dashed line");
    // It goes on from the newest reading, and the frame's top is the limit.
    expect(from).toEqual(plot.observed[plot.observed.length - 1]);
    expect(from.x).toBeCloseTo(40 / 160);
    expect(to).toMatchObject({ x: 1, y: 1, usedPct: 100 });
  });

  it("marks no run-out for a pace the reset stops below the limit", () => {
    const lasting = windowStanding({
      usedPct: 62,
      observed: climb(62, 1),
      forecast: { kind: "lasts", outAt: NOW + 5 * HOUR, endPct: 74 },
      paceEnds: { at: NOW + 2 * HOUR, usedPct: 74 },
    });
    const plot = present(burnPlot(lasting, NOW), "the lasting window's plot");
    expect(plot.out).toBeNull();
    const [, end] = present(plot.projected, "the dashed line");
    expect(end.x).toBe(1);
    expect(end.y).toBeLessThan(1);
  });

  it("wears no colour for a run-out too close to the reset", () => {
    const close = { ...doomed, forecast: { kind: "out", outAt: NOW + 2 * HOUR, urgency: "tooClose" } as const };
    expect(burnPlot(close, NOW)?.out).toEqual({ x: 1, y: 1, level: null });
  });

  it("draws the readings alone, up to now, without a pace", () => {
    const readings = [{ at: NOW - 40 * MINUTE, usedPct: 40 }, { at: NOW - 20 * MINUTE, usedPct: 45 }];
    const plot = present(burnPlot(windowStanding({ usedPct: 45, observed: readings }), NOW), "the plot");
    expect([plot.projected, plot.out]).toEqual([null, null]);
    expect(plot.observed.map((point) => point.x)).toEqual([0, 0.5]);
  });

  it("is no plot for one reading alone, readings at one instant, or a window that is over", () => {
    expect(burnPlot(windowStanding(), NOW)).toBeNull();
    expect(burnPlot(windowStanding({ observed: [] }), NOW)).toBeNull();
    const twin = { at: NOW, usedPct: 10 };
    expect(burnPlot(windowStanding({ observed: [twin, { ...twin }] }), NOW)).toBeNull();
    expect(burnPlot({ ...doomed, over: true }, NOW)).toBeNull();
  });

  it("follows the data in height, so a quiet window still reads", () => {
    const quiet = windowStanding({ usedPct: 10, observed: climb(10, 0) });
    // Against the limit it would lie on its own axis.
    expect(present(burnPlot(quiet, NOW), "the quiet plot").observed[0]?.y).toBeGreaterThan(0.5);
  });
});
