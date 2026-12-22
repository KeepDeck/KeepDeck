import { describe, expect, it } from "vitest";
import { inZone } from "../time.testSupport";
import { nextStep, stepStart, type TimelineGranularity } from "./fold";

const at = (iso: string) => new Date(iso).getTime();
/** The step `from` falls in, and the ones after it. */
const steps = (from: string, granularity: TimelineGranularity, count: number) => {
  const out = [stepStart(at(from), granularity)];
  while (out.length < count) out.push(nextStep(out[out.length - 1] ?? NaN, granularity));
  return out;
};

describe("the steps of a chart", () => {
  it("go from local midnight to local midnight, across a day of 25 hours too", () => {
    inZone("Europe/Berlin", () => {
      expect(steps("2026-10-24T13:30:00+02:00", "day", 4)).toEqual([
        at("2026-10-24T00:00:00+02:00"), at("2026-10-25T00:00:00+02:00"), at("2026-10-26T00:00:00+01:00"), at("2026-10-27T00:00:00+01:00"),
      ]);
    });
  });

  it("are whole hours of the reader's clock, in a zone of half an hour too", () => {
    inZone("Asia/Kolkata", () => {
      expect(steps("2026-11-10T22:40:00+05:30", "hour", 3)).toEqual([
        at("2026-11-10T22:00:00+05:30"), at("2026-11-10T23:00:00+05:30"), at("2026-11-11T00:00:00+05:30"),
      ]);
    });
  });

  it("are two for an hour the clock shows twice, and none for one it skips", () => {
    inZone("Europe/Berlin", () => {
      expect(steps("2026-10-25T01:10:00+02:00", "hour", 4)).toEqual([
        at("2026-10-25T01:00:00+02:00"), at("2026-10-25T02:00:00+02:00"), at("2026-10-25T02:00:00+01:00"), at("2026-10-25T03:00:00+01:00"),
      ]);
      expect(steps("2026-03-29T01:10:00+01:00", "hour", 2)).toEqual([at("2026-03-29T01:00:00+01:00"), at("2026-03-29T03:00:00+02:00")]);
    });
  });
});
