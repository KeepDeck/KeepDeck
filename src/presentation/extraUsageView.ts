import type { ExtraUsage } from "@keepdeck/plugin-api";
import { limitLevel } from "../domain/usage";
import { readingAge, usageLevelClass, type ToneText } from "./usageView";

/** What a surface says of an account's Extra Usage — kimi's own rows: the
 * month's spend, its cap or "Unlimited", and the balance left — and, as a
 * window's, its reading's age once a partial report has left it standing. */
export interface ExtraUsageView {
  label: string;
  /** Spent this month: "$12.50". */
  used: string;
  /** The month's spend against its cap — the fill and its level's class;
   * null without a cap. */
  bar: { fillPct: number; className?: string } | null;
  /** Under it, one per line: the spend's period, the cap, the balance, and
   * how old the reading is when older than its account says. */
  lines: ToneText[];
}

export function extraUsageView(account: { reportedAt: number }, extra: ExtraUsage, now: number): ExtraUsageView {
  const amount = (value: number) => formatMoney(value, extra.currency);
  const cap = extra.monthlyCap;
  const fillPct = cap === null ? null : cap > 0 ? Math.min(100, (extra.usedThisMonth / cap) * 100) : 100;
  const level = fillPct === null ? "ok" : limitLevel(fillPct);
  const className = level === "ok" ? undefined : usageLevelClass(level);
  const age = readingAge(account, extra, now);
  return {
    label: "Extra Usage",
    used: amount(extra.usedThisMonth),
    bar: fillPct === null ? null : { fillPct, ...(className ? { className } : {}) },
    lines: [
      { text: "Used this month" },
      { text: `Monthly limit ${cap === null ? "Unlimited" : amount(cap)}` },
      ...(extra.balance === undefined ? [] : [{ text: `Balance ${amount(extra.balance)}` }]),
      ...(age ? [age] : []),
    ],
  };
}

/** An amount in its currency, as the app writes numbers ("en-US"); a code
 * Intl does not take is written after the amount, as kimi writes it. */
function formatMoney(value: number, currency: string): string {
  try {
    return new Intl.NumberFormat("en-US", { style: "currency", currency }).format(value);
  } catch {
    return `${value.toFixed(2)} ${currency}`;
  }
}
