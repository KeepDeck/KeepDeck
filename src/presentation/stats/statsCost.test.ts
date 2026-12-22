import { describe, expect, it } from "vitest";
import { partCost, sumCoverage } from "./statsCost";
import { sumOf } from "./usageReply.testSupport";

describe("the note on costs", () => {
  const SOURCE =
    "Costs are estimated from each model maker's list price at the time of the call (models.dev), not subscription charges.";
  /** A thousand tokens for a dollar, so many of them without a price. */
  const priced = (unpriced: number, approximate = false) =>
    sumOf({ input: 1_000 }, { costs: { input: 1 }, unpriced: { input: unpriced }, approximate });

  it("names a fully priced period as estimates from list prices, never as charges", () => {
    expect(sumCoverage(priced(0))).toBe(SOURCE);
  });

  it("says when some prices were stand-ins", () => {
    expect(sumCoverage(priced(0, true))).toBe(`${SOURCE} Some are approximate, priced by the nearest known rate.`);
  });

  it("says how much of the usage no price covers", () => {
    expect(sumCoverage(priced(250))).toBe(
      `${SOURCE} 25% of tokens ran on models without a known price and are not counted; a sum marked “+” leaves them out.`,
    );
    // A sliver is never rounded away to "0%", nor all but one up to "100%".
    expect(sumCoverage(priced(1))).toContain("<1% of tokens");
    expect(sumCoverage(priced(997))).toContain(">99% of tokens");
  });

  it("keeps the tokens on offer when nothing in the period has a price", () => {
    expect(sumCoverage(sumOf({ input: 1_000 }))).toBe(
      "No model in this period has a known price. Token totals remain available.",
    );
    expect(sumCoverage(sumOf({}))).toBe(SOURCE);
  });
});

describe("what a sum cost", () => {
  it("is an estimate once something was priced, and a dash — never $0 — before", () => {
    expect(partCost({ costUsd: 1.5, unpriced: 0 })).toBe("≈$1.50");
    expect(partCost({ costUsd: 0, unpriced: 0 })).toBe("≈$0.00");
    // Unpriced usage alone is unknown, never free; beside a priced sum it is "+".
    expect(partCost({ costUsd: null, unpriced: 10 })).toBe("—");
    expect(partCost({ costUsd: 1.5, unpriced: 10 })).toBe("≈$1.50+");
  });
});
