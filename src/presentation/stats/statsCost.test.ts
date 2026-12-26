import { describe, expect, it } from "vitest";
import { partCost } from "./statsCost";

describe("what a sum cost", () => {
  it("is an estimate once something was priced, and a dash — never $0 — before", () => {
    expect(partCost({ costUsd: 1.5, unpriced: 0 })).toBe("≈$1.50");
    expect(partCost({ costUsd: 0, unpriced: 0 })).toBe("≈$0.00");
    // Unpriced usage alone is unknown, never free; beside a priced sum it is "+".
    expect(partCost({ costUsd: null, unpriced: 10 })).toBe("—");
    expect(partCost({ costUsd: 1.5, unpriced: 10 })).toBe("≈$1.50+");
  });
});
