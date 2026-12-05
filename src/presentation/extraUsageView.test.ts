import { describe, expect, it } from "vitest";
import type { ExtraUsage } from "@keepdeck/plugin-api";
import { extraUsageView } from "./extraUsageView";

describe("extraUsageView", () => {
  const wallet = (over: Partial<ExtraUsage> = {}): ExtraUsage => ({
    currency: "USD",
    usedThisMonth: 50,
    monthlyCap: 200,
    balance: 100,
    ...over,
  });

  it("says the month's spend, its cap and the balance, each in its currency", () => {
    expect(extraUsageView(wallet())).toEqual({
      label: "Extra Usage",
      used: "$50.00",
      bar: { fillPct: 25 },
      lines: ["Monthly limit $200.00", "Balance $100.00"],
    });
    expect(extraUsageView(wallet({ currency: "CNY", usedThisMonth: 12.5 })).used).toBe("CN¥12.50");
  });

  it("colours the cap's bar by the limits' own thresholds, full at the cap and past it", () => {
    expect(extraUsageView(wallet({ usedThisMonth: 130 })).bar).toEqual({ fillPct: 65, className: "usage-level--warn" });
    expect(extraUsageView(wallet({ usedThisMonth: 170 })).bar).toEqual({ fillPct: 85, className: "usage-level--critical" });
    expect(extraUsageView(wallet({ usedThisMonth: 250 })).bar).toEqual({ fillPct: 100, className: "usage-level--critical" });
  });

  it("has no bar and says Unlimited without a cap", () => {
    const view = extraUsageView(wallet({ monthlyCap: null }));
    expect(view.bar).toBeNull();
    expect(view.lines[0]).toBe("Monthly limit Unlimited");
  });

  it("says no balance where the provider keeps none", () => {
    const { balance: _balance, ...unbalanced } = wallet();
    expect(extraUsageView(unbalanced).lines).toEqual(["Monthly limit $200.00"]);
  });

  it("writes an amount after itself in a currency Intl does not take", () => {
    expect(extraUsageView(wallet({ currency: "credits" }))).toMatchObject({
      used: "50.00 credits",
      lines: ["Monthly limit 200.00 credits", "Balance 100.00 credits"],
    });
  });
});
