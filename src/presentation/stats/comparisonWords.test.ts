import { describe, expect, it } from "vitest";
import type { UsageComparison } from "../../ipc/generated/usage/UsageComparison";
import type { UsagePeriod } from "../../ipc/generated/usage/UsagePeriod";
import { comparisonView } from "./comparisonWords";

const TODAY: UsagePeriod = { kind: "today" };
const DAYS: UsagePeriod = { kind: "last", days: 90 };
const DAY: UsagePeriod = { kind: "days", first: "2026-12-16", last: "2026-12-16" };
const WEEK: UsagePeriod = { kind: "days", first: "2026-12-28", last: "2027-01-03" };
const words = (kind: Exclude<UsageComparison["kind"], "changed">, span: UsagePeriod) => {
  const { change, caption } = comparisonView({ kind }, span, "spend");
  expect(change, `${kind} has no arrow`).toBeNull();
  return caption;
};

describe("a figure against the time before", () => {
  it("names what it is compared with beside a comparison alone", () => {
    expect(comparisonView({ kind: "changed", by: -0.2 }, DAYS, "spend")).toEqual({ change: { text: "↓ 20%", tone: "good" }, caption: "vs the 90 days before" });
    expect(comparisonView({ kind: "changed", by: 0.5 }, TODAY, "tokens")).toEqual({ change: { text: "↑ 50%", tone: "flat" }, caption: "vs yesterday at this time" });
  });

  it("says by its reason why there is none", () => {
    expect([words("noUsage", TODAY), words("noUsage", { kind: "last", days: 7 })]).toEqual(["no usage today", "no usage in 7 days"]);
    expect(words("noPriorPeriod", { kind: "all" })).toBe("all recorded usage");
    expect([words("ledgerTooYoung", DAYS), words("ledgerTooYoung", TODAY)]).toEqual(["no full 90 days before to compare with", "no full day before to compare with"]);
    expect([words("noUsage", DAY), words("noUsage", WEEK)]).toEqual(["no usage that day", "no usage in those days"]);
    expect([words("ledgerTooYoung", DAY), words("ledgerTooYoung", WEEK)]).toEqual(["no full day before to compare with", "no full 7 days before to compare with"]);
    expect([words("nothingBefore", DAYS), words("tooMuchUnpriced", DAYS)]).toEqual(["no comparable period before", "no comparable period before"]);
  });
});
