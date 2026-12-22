import { describe, expect, it } from "vitest";
import type { UsagePart } from "../../ipc/generated/usage/UsagePart";
import { sumOf } from "./usageReply.testSupport";
import { changeView, DEFAULT_STATS_MEASURE, formatAmount, measureNote, sumAmount, usedAmount } from "./statsMeasures";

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

  it("notes the money's source, and says nothing of tokens", () => {
    const sum = sumOf({ input: 2_400 }, { costs: { input: 1.5 } });
    expect(measureNote(sum, "spend")).toMatch(/^Costs are estimated.*subscription charges\.$/);
    expect(measureNote(sum, "tokens")).toBeNull();
  });

  it("names what the writes to the cache cost where it is told, by the words of every other cost", () => {
    const note = (cacheWrites: UsagePart) => measureNote(sumOf({ input: 1 }, { costs: { input: 1 } }), "spend", cacheWrites);
    const part = (tokens: number, costUsd: number | null, unpriced = 0) => ({ tokens, costUsd, unpriced });
    expect(note(part(64_900_000, 260))).toMatch(/ Cache writes are ≈\$260\.00 of the total\.$/);
    expect(note(part(64_900_000, 260, 9))).toMatch(/ Cache writes are ≈\$260\.00\+ of the total\.$/);
    expect(note(part(9, null, 9)), "no known price").not.toContain("Cache writes");
    expect(note(part(0, 0)), "none").not.toContain("Cache writes");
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
