/**
 * How usage data reads: amounts, shares and models. Pure. How a time reads is
 * presentation/format.ts's.
 */

export type UsageLevel = "ok" | "warn" | "critical";

/** Context-window thresholds: amber at 75% (autocompact territory), red at 90. */
export function contextLevel(usedPct: number): UsageLevel {
  if (usedPct >= 90) return "critical";
  if (usedPct >= 75) return "warn";
  return "ok";
}

/** A share of a whole (0–1) as a whole percent. A share between none and
 * all never rounds onto either end — "<1%" and ">99%" — so a sliver never
 * reads as nothing and a near-whole never as everything. */
export function formatShare(share: number): string {
  if (share > 0 && share < 0.005) return "<1%";
  if (share < 1 && share >= 0.995) return ">99%";
  return `${Math.round(share * 100)}%`;
}

/** "42%" or "58% left" — the user picks which direction the number runs;
 * threshold COLOR always follows % used regardless. Used rounds UP (the
 * CLIs' own /usage panels ceil; understating consumption reads as a bug —
 * field report: claude said 5%, a rounded chip said 4). */
export function formatPct(usedPct: number, display: "used" | "left"): string {
  const pct = Math.min(100, Math.ceil(usedPct));
  return display === "left" ? `${100 - pct}% left` : `${pct}%`;
}

/** For usage nobody told the model of. */
export const UNKNOWN_MODEL = "Unknown model";

/** THE display name of a model field — one fallback for every surface
 * (the weeks rows, the recap, the Models table): the price catalogue's name
 * for it when it has one, else the booked model key. Missing and EMPTY are
 * the same unknown: two spellings (`??` vs `||`) had already diverged,
 * rendering one ledger event two different ways inside one dialog. */
export function modelLabel(
  model: string | null | undefined,
  name?: string | null,
): string {
  return name || model || UNKNOWN_MODEL;
}

/** Dollars, the ONE way: four decimals while sub-cent amounts would vanish,
 * cents while they matter, whole grouped dollars once they don't. `approx`
 * prefixes "≈" — costs are estimates, not invoices. The display
 * value is rounded BEFORE its format branch is chosen: toFixed can promote
 * 999.995 across the grouping boundary the branch is gated on, rendering
 * an ungrouped "1000.00". A positive amount too small for four decimals
 * shows a floor ("<$0.0001") instead of a "$0.0000" that reads as free. */
export function formatUsd(value: number, opts: { approx?: boolean } = {}): string {
  const prefix = opts.approx === true ? "≈" : "";
  if (value === 0) return `${prefix}$0.00`;
  if (value < 0.01) {
    return value < 0.00005
      ? `${prefix}<$0.0001`
      : `${prefix}$${value.toFixed(4)}`;
  }
  const cents = Math.round(value * 100) / 100;
  return cents < 1_000
    ? `${prefix}$${cents.toFixed(2)}`
    : `${prefix}$${Math.round(value).toLocaleString("en-US")}`;
}

/** A token count as a compact, glanceable string: "812", "15.5k", "1.2M",
 * "5B", "1T". One decimal that a whole number drops ("15.0k" → "15k");
 * sub-thousand counts stay exact. Non-finite or ≤0 is "0". Every boundary
 * promotes at 999.95 of the lower unit so a value never renders as "1000k",
 * "1000M" or "1000B" — the T tier exists because the achievements ladder
 * already names a trillion. */
export function formatTokens(n: number): string {
  if (!Number.isFinite(n) || n <= 0) return "0";
  if (n < 1000) return String(Math.round(n));
  const oneDp = (x: number) => {
    const v = Math.round(x * 10) / 10;
    return Number.isInteger(v) ? String(v) : v.toFixed(1);
  };
  const k = n / 1000;
  if (k < 999.95) return `${oneDp(k)}k`;
  const m = n / 1_000_000;
  if (m < 999.95) return `${oneDp(m)}M`;
  const b = n / 1_000_000_000;
  return b < 999.95 ? `${oneDp(b)}B` : `${oneDp(n / 1_000_000_000_000)}T`;
}
