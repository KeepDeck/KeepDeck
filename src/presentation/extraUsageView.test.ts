import { describe, expect, it } from "vitest";
import type { ExtraUsage } from "@keepdeck/plugin-api";
import { extraUsageView } from "./extraUsageView";

describe("extraUsageView", () => {
  const NOW = 1_800_000_000_000;
  const MINUTE = 60_000;
  const account = { reportedAt: NOW };
  const wallet = (over: Partial<ExtraUsage> = {}): ExtraUsage => ({
    currency: "USD",
    usedThisMonth: 50,
    monthlyCap: 200,
    balance: 100,
    ...over,
  });
  const view = (extra: ExtraUsage) => extraUsageView(account, extra, NOW);
  const texts = (extra: ExtraUsage) => view(extra).lines.map((line) => line.text);

  it("says the month's spend, its period, its cap and the balance, each in its currency", () => {
    expect(view(wallet())).toEqual({
      label: "Extra Usage",
      used: "$50.00",
      bar: { fillPct: 25 },
      lines: [{ text: "Used this month" }, { text: "Monthly limit $200.00" }, { text: "Balance $100.00" }],
    });
    expect(view(wallet({ currency: "CNY", usedThisMonth: 12.5 })).used).toBe("CN¥12.50");
  });

  it("colours the cap's bar by the limits' own thresholds, full at the cap and past it", () => {
    expect(view(wallet({ usedThisMonth: 130 })).bar).toEqual({ fillPct: 65, className: "usage-level--warn" });
    expect(view(wallet({ usedThisMonth: 170 })).bar).toEqual({ fillPct: 85, className: "usage-level--critical" });
    expect(view(wallet({ usedThisMonth: 250 })).bar).toEqual({ fillPct: 100, className: "usage-level--critical" });
  });

  it("has no bar and says Unlimited without a cap", () => {
    expect(view(wallet({ monthlyCap: null })).bar).toBeNull();
    expect(texts(wallet({ monthlyCap: null }))).toContain("Monthly limit Unlimited");
  });

  it("says no balance where the provider keeps none", () => {
    const { balance: _balance, ...unbalanced } = wallet();
    expect(texts(unbalanced)).toEqual(["Used this month", "Monthly limit $200.00"]);
  });

  it("says how old its reading is once a partial report has left it standing a while", () => {
    // Read 45 minutes before its account's newest report: stale, said in amber.
    expect(view(wallet({ readAt: NOW - 45 * MINUTE })).lines).toContainEqual({ text: "Updated 45m ago", className: "usage-level--warn" });
    // A few minutes behind is not yet worth saying.
    expect(texts(wallet({ readAt: NOW - 5 * MINUTE }))).not.toContain("Updated 5m ago");
  });

  it("writes an amount after itself in a currency Intl does not take", () => {
    const credits = view(wallet({ currency: "credits" }));
    expect(credits.used).toBe("50.00 credits");
    expect(credits.lines.map((line) => line.text)).toEqual(["Used this month", "Monthly limit 200.00 credits", "Balance 100.00 credits"]);
  });
});
