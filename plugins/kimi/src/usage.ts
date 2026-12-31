import {
  asCount,
  asFiniteNumber,
  asNonEmptyString,
  carriedRecord,
  clampPercent,
  isJsonRecord,
  parseInstant,
  parseJsonRecord,
  PERIOD_MINUTES,
  reportedLimits,
  toHundredths,
  utcMonthBefore,
  type CallTokens,
  type CarriedRecord,
  type ExtraUsage,
  type LimitsNormalizer,
  type TailWatch,
  type UsageCall,
  type UsageNormalizer,
  type UsagePart,
  type UsageWindow,
} from "@keepdeck/plugin-api";
import type { KimiModelTable } from "./models";
import { kimiModelWatches } from "./reportedModel";

/**
 * Kimi usage — two normalizers because kimi splits its data in two:
 *
 * - The session's wire.jsonl, tailed by the host (`{agent:"kimi", event}`),
 *   holds a PER-REQUEST `usage.record` — one call each, its input
 *   components THAT turn's context occupancy, and the alias of the model it
 *   ran on. The window that occupancy is measured against is the model's,
 *   from kimi's config (./models.ts). Before kimi 2.6.0 the wire also held a
 *   trimmed `llm.request` naming the bare model id a request went to; it
 *   still says what a name from the user's own config stands for
 *   ([`bookedModel`]). Each subagent writes a
 *   wire of its own beside the main one (`agents/<id>/wire.jsonl`). NOTE:
 *   this on-disk shape is kimi-code's less-documented internal log (not the
 *   documented wire-mode JSON-RPC surface) — kimi has changed it before.
 * - Account rate-limit windows exist NOWHERE on disk — kimi's own /usage
 *   queries the network. The host polls the usages endpoint while a kimi
 *   pane is live; [`normalizeKimiUsages`] reads the response document.
 */

/**
 * Where a kimi session keeps its agents' wires: `<session>/agents`, the main
 * agent's beside each subagent's — every one of them the session's spend.
 */
export function kimiAgentsDirectory(store: string): string {
  return store.replace(/\/agents\/[^/]+\/[^/]+$/, "/agents");
}

/**
 * Which wire records carry the numbers.
 *
 * `usage.record` rides TWO lanes: the pane's occupancy, with the model whose
 * window it is measured against (`usage`), and a call (`calls`).
 * `llm.request`, written by kimi before 2.6.0 only, names the bare model id
 * a request went to (`calls`, as the context of the calls after it). Its `maxTokens` was the
 * request's output cap, never the window, so it feeds no gauge. Each lane's
 * watch keeps only what its reading needs: the full request carries the
 * prompt, and naming a few scalars is what keeps a conversation inside the
 * store. The records of what the conversation runs on come first
 * ([`kimiModelWatches`]): they are no calls and feed no reading here.
 *
 * Kimi writes a call ONCE and gives it no id: its place in the wire is its
 * id. A fork copies the wire whole, places and original times alike — the
 * usage history drops those copies by their time, as older than the fork.
 */
export const kimiUsageWatches: readonly TailWatch[] = [
  ...kimiModelWatches,
  {
    match: [{ key: "type", equals: "usage.record" }],
    keep: ["type", "model", "usage", "usageScope"],
    lane: "usage",
  },
  {
    match: [{ key: "type", equals: "llm.request" }],
    // `model` is the bare id the request went to ("k3-256k"); `modelAlias`
    // is only the name kimi shows for it.
    keep: ["model"],
    lane: "calls",
    context: true,
  },
  {
    match: [{ key: "type", equals: "usage.record" }],
    keep: ["type", "model", "usage", "usageScope"],
    lane: "calls",
  },
];

/** A count, or 0 for anything that is not one. */
function count(value: unknown): number {
  const counted = asFiniteNumber(value);
  return counted !== undefined && counted > 0 ? counted : 0;
}

/**
 * A kimi token bag in the canonical classes: kimi already counts its fresh
 * input (`inputOther`) apart from the cache read and the cache write, and
 * states no reasoning of its own.
 */
function kimiTokens(bag: Record<string, unknown>): CallTokens {
  return {
    input: count(bag.inputOther),
    cacheRead: count(bag.inputCacheRead),
    cacheWrite: count(bag.inputCacheCreation),
    output: count(bag.output),
  };
}

/** The provider kimi's calls are booked under, and the one kimi's own models
 * are named by in its config and on the wire ("kimi-code/k3"). */
const PROVIDER = "kimi-code";

/**
 * The model a `usage.record` is booked under. Kimi's own model is booked by
 * its bare id, since the host puts the provider before it, and the record is
 * believed before any request: kimi has written no `llm.request` since
 * 2.6.0, so in a session begun before that the last one may name another
 * model than the call ran on. A name from the user's own config says no
 * model by itself: the last request does, and without one the name stands.
 */
function bookedModel(carried: CarriedRecord): string | undefined {
  const named = asNonEmptyString(carried.record.model);
  const own = `${PROVIDER}/`;
  if (named?.startsWith(own)) return asNonEmptyString(named.slice(own.length));
  return (carried.context ? asNonEmptyString(carried.context.model) : undefined) ?? named;
}

/** One `usage.record` as its call — none without its place, its time or a
 * model to book it under. */
function kimiCall(carried: CarriedRecord): UsageCall | null {
  const usage = carried.record.usage;
  const model = bookedModel(carried);
  if (!carried.ref || carried.at === undefined || !isJsonRecord(usage) || !model) return null;
  return {
    id: `${carried.ref.file}#${carried.ref.offset}`,
    at: carried.at,
    provider: PROVIDER,
    model,
    tokens: kimiTokens(usage),
  };
}

/** The wire normalizer of one registration, reading each record's window
 * from that registration's model table. */
export function kimiWireNormalizer(models: Pick<KimiModelTable, "windowOf">): UsageNormalizer {
  return (payload, at) => normalizeKimiWire(payload, at, models);
}

function normalizeKimiWire(
  payload: Parameters<UsageNormalizer>[0],
  at: number,
  models: Pick<KimiModelTable, "windowOf">,
): ReturnType<UsageNormalizer> {
  const carried = carriedRecord(payload);
  if (!carried) return null;
  const event = carried.record;

  if (carried.lane === "calls") {
    if (event.type !== "usage.record") return null;
    const call = kimiCall(carried);
    return { account: null, pane: null, calls: call ? [call] : [] };
  }

  if (event.type !== "usage.record") return null;

  const usage = isJsonRecord(event.usage) ? event.usage : undefined;
  const input = usage ? asFiniteNumber(usage.inputOther) : undefined;
  const cacheRead = usage ? asFiniteNumber(usage.inputCacheRead) : undefined;
  const cacheWrite = usage ? asFiniteNumber(usage.inputCacheCreation) : undefined;

  // A record kimi scopes to the SESSION rather than to a turn is not a turn:
  // it is a request the session made on its own behalf, and the one that
  // exists is compaction — the wire brackets it between
  // `full_compaction.begin` and `full_compaction.complete`.
  //
  // Its COST is real and counts — it rides the calls lane like any request.
  // Its input is not the context: it is the context that was just thrown
  // away. Read as a turn, it puts the pre-compaction size on the gauge at
  // the exact moment the context emptied — measured on three sessions, 305k
  // shown against a real 39k, 242k against 35k, and 213k against 2k — and it
  // stands there until the next real turn. So it is no reading of "what is
  // in the window".
  const perTurn = event.usageScope !== "session";
  // The request's full input (fresh + cache read + cache write) is what
  // occupies the context; the window is the model's, from kimi's config.
  const occupied =
    perTurn &&
    (input !== undefined || cacheRead !== undefined || cacheWrite !== undefined)
      ? (input ?? 0) + (cacheRead ?? 0) + (cacheWrite ?? 0)
      : undefined;
  if (occupied === undefined) return { account: null, pane: null };
  const model = asNonEmptyString(event.model);
  const windowTokens = model === undefined ? undefined : models.windowOf(model);

  return {
    account: null,
    pane: {
      agent: "kimi",
      context: { usedTokens: occupied, ...(windowTokens !== undefined && { windowTokens }) },
      reportedAt: at,
    },
  };
}

/**
 * The usages document → account windows. kimi serves its plan's limits
 * under `usages`, each as a share (`used_ratio`, 0–1, a number or a numeric
 * string) with its own `reset_time`, and each only when the plan has it:
 * the rolling 5h and week, and the month — `limit_month_total`, the whole
 * subscription's, chat and Code together. The month is a calendar month: it
 * began one UTC month before its reset. `limit_month_code` is Code's share
 * OF that month, not a limit of its own: no window, but the month's parts —
 * kimi's chat (the total less Code) and Code, as kimi shows them. This is all
 * kimi itself reads (kimi-code ≥ 0.43.1), with the booster wallet beside
 * it ([`boosterWallet`]); the older `usage`, `limits[]` and `totalQuota`
 * keys are not read.
 */
const QUOTA_WINDOWS = [
  ["limit_5h", PERIOD_MINUTES.fiveHours],
  ["limit_7d", PERIOD_MINUTES.week],
  ["limit_month_total", PERIOD_MINUTES.month],
] as const;

export const normalizeKimiUsages: LimitsNormalizer = (body, at) => {
  const raw = parseJsonRecord(body);
  if (!raw) return null;
  const usages = isJsonRecord(raw.usages) ? raw.usages : {};
  const extraUsage = boosterWallet(raw.boosterWallet);
  const windows: UsageWindow[] = [];
  let unread = false;
  for (const [key, windowMinutes] of QUOTA_WINDOWS) {
    if (usages[key] === undefined) continue;
    const window = quotaWindow(usages[key], windowMinutes);
    if (!window) unread = true;
    else if (windowMinutes !== PERIOD_MINUTES.month) windows.push(window);
    else windows.push({ ...window, parts: monthParts(ratioOf(usages[key]) ?? 0, usages.limit_month_code) });
  }
  // A limit the document names but that cannot be read is not one the plan
  // lacks: a partial claim leaves its last reading standing.
  return windows.length > 0 || extraUsage
    ? reportedLimits(windows, at, { partial: unread, ...(extraUsage ? { extraUsage } : {}) })
    : null;
};

/**
 * kimi's booster wallet → the account's Extra Usage, read as kimi reads it
 * (kimi-code's managed usage): a BOOSTER balance with an amount above zero,
 * or none. The balance is fixed point, a million to the cent, a sliver under
 * a cent counting as one; the month's spend and cap are cents, the cap
 * holding only when enabled and above zero; the currency is the cap's, else
 * the spend's, else USD. Cents become major units as kimi shows them: a
 * hundred to the unit.
 */
function boosterWallet(raw: unknown): ExtraUsage | undefined {
  if (!isJsonRecord(raw) || !isJsonRecord(raw.balance) || raw.balance.type !== "BOOSTER") return undefined;
  const amount = wholeNumber(raw.balance.amount);
  if (amount === undefined || amount <= 0) return undefined;
  const left = wholeNumber(raw.balance.amountLeft);
  const cap = money(raw.monthlyChargeLimit);
  const used = money(raw.monthlyUsed);
  const capped = raw.monthlyChargeLimitEnabled === true && cap !== undefined && cap.cents > 0;
  return {
    currency: asNonEmptyString(cap?.currency) ?? asNonEmptyString(used?.currency) ?? "USD",
    usedThisMonth: (used?.cents ?? 0) / 100,
    monthlyCap: capped ? cap.cents / 100 : null,
    balance: (left === undefined ? 0 : fixedPointCents(left)) / 100,
  };
}

/** A `{priceInCents, currency}` amount, or undefined without its cents. */
function money(raw: unknown): { cents: number; currency: unknown } | undefined {
  if (!isJsonRecord(raw)) return undefined;
  const cents = wholeNumber(raw.priceInCents);
  return cents === undefined ? undefined : { cents, currency: raw.currency };
}

/** A whole number from a number or a numeric string, its fraction dropped. */
function wholeNumber(value: unknown): number | undefined {
  const number = asCount(value);
  return number === undefined ? undefined : Math.trunc(number);
}

/** A fixed-point amount in cents: a million to the cent, a sliver under a
 * cent counting as one. */
function fixedPointCents(value: number): number {
  const cents = value / 1_000_000;
  return cents > 0 && cents < 1 ? 1 : Math.round(cents);
}

/** The month's use, split with kimi's own arithmetic at kimi's own
 * precision, so that the one rounding a caption does says what kimi says:
 * Code's share, read from its own entry (none read is none spent) and held
 * to 0–1; the chat's, the total as served less Code's, to a millionth, then
 * held to 0–1. No hundredths here — rounding twice can round up across a
 * half. */
function monthParts(totalRatio: number, codeEntry: unknown): UsagePart[] {
  const code = clampRatio(ratioOf(codeEntry) ?? 0);
  const chat = clampRatio(Math.round((totalRatio - code) * 1e6) / 1e6);
  return [
    { name: "kimi", usedPct: chat * 100 },
    { name: "code", usedPct: code * 100 },
  ];
}

function clampRatio(ratio: number): number {
  return Math.min(1, Math.max(0, ratio));
}

/** An entry's share as served (`used_ratio`), or undefined without one. */
function ratioOf(entry: unknown): number | undefined {
  return isJsonRecord(entry) ? asCount(entry.used_ratio) : undefined;
}

/** A share as a percent in hundredths, within 0–100. */
function percentOf(ratio: number): number {
  return toHundredths(clampPercent(ratio * 100));
}

/** An entry's share as a percent, or undefined without a readable one. */
function sharePct(entry: unknown): number | undefined {
  const ratio = ratioOf(entry);
  return ratio === undefined ? undefined : percentOf(ratio);
}

/** One `usages` entry → its window, or null without a readable share. */
function quotaWindow(entry: unknown, windowMinutes: number): UsageWindow | null {
  const usedPct = sharePct(entry);
  if (usedPct === undefined || !isJsonRecord(entry)) return null;
  const resetsAt = parseInstant(entry.reset_time) ?? null;
  const monthly = windowMinutes === PERIOD_MINUTES.month && resetsAt !== null;
  return {
    usedPct,
    resetsAt,
    windowMinutes,
    ...(monthly ? { startsAt: utcMonthBefore(resetsAt) } : {}),
  };
}
