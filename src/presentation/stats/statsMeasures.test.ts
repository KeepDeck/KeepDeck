import { describe, expect, it } from "vitest";
import { sumOf } from "./usageReply.testSupport";
import { changeView, DEFAULT_STATS_MEASURE, formatAmount, sumAmount, usedAmount } from "./statsMeasures";

describe("the measure Statistics opens on", () => {
  it("is tokens — work every row has — until the reader picks money", () => {
    expect(DEFAULT_STATS_MEASURE).toBe("tokens");
  });
});

describe("an amount in a measure", () => {
  it("says a sum as money — never free, marked when part is unpriced — or as tokens less cache reads", () => {
    const tokens = { input: 2_400, cacheReads: 90_000 };
    const sum = sumOf(tokens, { costs: { input: 1, cacheReads: 0.5 } });
    expect([sumAmount(sum, "spend"), sumAmount(sum, "tokens")]).toEqual(["≈$1.50", "2.4k"]);
    expect([sumAmount(sumOf(tokens), "spend"), sumAmount(sumOf(tokens), "tokens")]).toEqual(["—", "2.4k"]);
    expect(sumAmount(sumOf(tokens, { costs: { input: 1.5 }, unpriced: { cacheReads: 9 } }), "spend")).toBe("≈$1.50+");
    expect([usedAmount(sumOf({}), "spend"), usedAmount(sumOf({}), "tokens")], "nothing used").toEqual(["—", "0"]);
    expect([formatAmount(2, "spend"), formatAmount(1_500_000, "tokens")]).toEqual(["≈$2.00", "1.5M"]);
  });
});

describe("a change", () => {
  it("reads spending less as good, more as bad, and a rounded zero as flat", () => {
    expect(changeView(-0.193, "spend")).toEqual({ text: "↓ 19%", tone: "good" });
    expect(changeView(0.5, "spend")).toEqual({ text: "↑ 50%", tone: "bad" });
    expect(changeView(0.004, "spend")).toEqual({ text: "±0%", tone: "flat" });
  });

  it("gives a change in tokens no tone: more work is not a cost", () => {
    expect(changeView(0.5, "tokens")).toEqual({ text: "↑ 50%", tone: "flat" });
    expect(changeView(-0.2, "tokens")).toEqual({ text: "↓ 20%", tone: "flat" });
  });
});
