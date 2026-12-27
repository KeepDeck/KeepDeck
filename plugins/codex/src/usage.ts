import { CODEX_SERVICE } from "./service";
import {
  allowanceWindow,
  asCount,
  asFiniteNumber,
  asNonEmptyString,
  carriedRecord,
  clampPercent,
  isJsonRecord,
  parseJsonRecord,
  PERIOD_MINUTES,
  percentWindow,
  reportedLimits,
  utcMonthBefore,
  type CallTokens,
  type CarriedRecord,
  type LimitsNormalizer,
  type LimitsRead,
  type PaneUsage,
  type PluginRpc,
  type TailWatch,
  type UsageCall,
  type UsageNormalizer,
  type UsageWindow,
} from "@keepdeck/plugin-api";

/**
 * Codex usage normalizer — this plugin owns the rollout-record schema, both
 * halves of it: which records carry the numbers (declared below) and what
 * they mean. A `token_count` brings the pane's context. A
 * `token_usage_record` is one call on the latest `turn_context` model.
 */

/**
 * Which rollout records carry the numbers.
 *
 * The calls are codex 0.166's `token_usage_record`s: one per response, with
 * the response's own id — the id that makes a call count once. The running
 * `token_count` totals are NOT read for spend: a fork copies its source's
 * `token_count` events into the new rollout (while it drops every
 * `token_usage_record`), and a context-window overflow resets them.
 *
 * `turn_context` is the calls' context: the host attaches its model to every
 * call after it. `collab_agent_spawn_end` names a subagent thread — a
 * rollout of its own, found by [`UsageTail.locate`] and read with this one.
 *
 * Every event class is matched one level down, on `payload.type`: its class
 * (`event_msg`) also carries the assistant's own text — and a spawn record
 * its prompt — so only the named fields travel.
 */
export const codexUsageWatches: readonly TailWatch[] = [
  {
    match: [{ key: "type", equals: "turn_context" }],
    keep: ["payload.model"],
    lane: "calls",
    context: true,
  },
  {
    match: [
      { key: "type", equals: "token_usage_record" },
      { key: "payload.response_id" },
    ],
    keep: ["type", "payload.response_id", "payload.usage"],
    lane: "calls",
  },
  {
    match: [
      { key: "type", equals: "event_msg" },
      { key: "payload.type", equals: "collab_agent_spawn_end" },
      { key: "payload.new_thread_id" },
    ],
    keep: ["type", "payload.new_thread_id"],
    lane: "calls",
    links: true,
  },
  {
    match: [
      { key: "type", equals: "event_msg" },
      { key: "payload.type", equals: "token_count" },
    ],
    keep: ["payload.type", "payload.info.model_context_window", "payload.info.last_token_usage.total_tokens"],
    lane: "usage",
  },
];

const CODEX_BUCKET = "codex";

/** The compatibility view may name another bucket if Codex's own is
 * missing. A map, when supplied, decides which entry to read. */
function appServerSnapshot(response: Record<string, unknown>): Record<string, unknown> | null {
  const buckets = response.rateLimitsByLimitId;
  if (buckets != null && !isJsonRecord(buckets)) return null;
  const snapshot = buckets == null ? response.rateLimits : buckets[CODEX_BUCKET];
  if (!isJsonRecord(snapshot)) return null;
  const id = snapshot.limitId;
  if (id != null && (typeof id !== "string" || id.trim().toLowerCase() !== CODEX_BUCKET)) return null;
  return snapshot;
}

/** A null field explicitly states there is no bar. An unreadable field
 * (undefined) invalidates the entire snapshot, including any removals. */
type WindowReading = UsageWindow | null | undefined;

function validReset(seconds: number): boolean {
  return Number.isSafeInteger(seconds) && seconds >= 0 && Number.isFinite(new Date(seconds * 1000).getTime());
}

function appServerWindow(value: unknown): WindowReading {
  if (value === null) return null;
  if (!isJsonRecord(value)) return undefined;
  if (typeof value.usedPercent !== "number" || value.usedPercent < 0) return undefined;
  const minutes = value.windowDurationMins ?? value.windowMinutes ?? null;
  if (minutes !== null && (typeof minutes !== "number" || !Number.isSafeInteger(minutes) || minutes <= 0)) return undefined;
  const reset = value.resetsAt;
  if (reset != null && (typeof reset !== "number" || !validReset(reset))) return undefined;
  return percentWindow({ usedPct: value.usedPercent, resetsAtSeconds: reset, windowMinutes: minutes }) ?? undefined;
}

function metered(window: UsageWindow | null, role: string): UsageWindow | null {
  return window && { ...window, meter: `${CODEX_BUCKET}/${role}` };
}

/** Codex sends decimal amounts. Number("0x0") or Number(" ") would
 * falsely confirm a zero cap and erase the cached monthly allowance. */
function allowanceCount(value: unknown): number | undefined {
  if (typeof value === "string" && !/^\d+(?:\.\d+)?$/.test(value)) return undefined;
  const count = asCount(value);
  return count !== undefined && count >= 0 ? count : undefined;
}

/**
 * The plan's absolute credit allowance — a member's spend cap. A business/
 * Enterprise account reports `primary`/`secondary` as null and carries its
 * quota here alone — `{limit:"16000", used:"5532.9…", remainingPercent:65,
 * resetsAt:<secs>}`, measured live; this poll is such an account's SOLE
 * source (the on-disk rollout events carry nulls too). Codex's own client
 * test reads one beside a rolling window too, so it is read whatever else
 * the account reports.
 *
 * The counts (shared math, strings and all) beat the integer-rounded
 * `remainingPercent`, which stays as the fallback for a shape carrying
 * only the percentage. No scope, deliberately: the allowance is the whole
 * account's, and a scope would hide it from the chip.
 *
 * A MONTH on the UTC calendar — codex's own word, not a guess from the
 * payload: its app-server documents `individualLimit` as the monthly spend,
 * its TUI titles the row "Monthly credit limit", and the gateway it is read
 * from serves one UTC monthly period (whose start the app-server drops). So
 * the window is a month by name and begins one UTC calendar month before
 * its reset — Dec 1 to Jan 1 is 31 days, Feb 1 to Mar 1 28 — and states no
 * start without a reset.
 *
 * An unlimited or zero cap has no percentage to display. Both explicitly
 * replace a previous allowance, just as a null field does.
 */
function planAllowanceWindow(value: unknown): WindowReading {
  if (value === null) return null;
  if (!isJsonRecord(value)) return undefined;
  const unlimited = value.limit === "unlimited";
  for (const field of [unlimited ? undefined : value.limit, value.used, value.remaining, value.remainingPercent]) {
    if (field !== undefined && allowanceCount(field) === undefined) return undefined;
  }
  const resetsSeconds = allowanceCount(value.resetsAt);
  if (value.resetsAt != null && (resetsSeconds === undefined || !validReset(resetsSeconds))) return undefined;
  if (unlimited || asCount(value.limit) === 0) return null;
  const resetsAt = resetsSeconds !== undefined ? resetsSeconds * 1000 : null;
  const month = {
    windowMinutes: PERIOD_MINUTES.month,
    ...(resetsAt !== null ? { startsAt: utcMonthBefore(resetsAt) } : {}),
  };
  const window = allowanceWindow(value, { resetsAt, ...month });
  if (window) return window;
  const remainingPct = asCount(value.remainingPercent);
  if (remainingPct === undefined) return undefined;
  return {
    usedPct: clampPercent(100 - remainingPct),
    resetsAt,
    ...month,
  };
}

/** One read of the account's limits from codex's own app-server — the
 * server and method this plugin's manifest declares (`exec.servers`). The
 * host releases the account service after the last read. Codex reads
 * its own credentials. */
export async function readCodexLimits(rpc: PluginRpc): Promise<LimitsRead> {
  const answer = await rpc.request({ server: "app-server", method: "account/rateLimits/read", shared: CODEX_SERVICE });
  return { body: answer.result, sourceAt: answer.sentAt };
}

/** Pre-0.137 snapshots have the two rolling slots and no spend control.
 * Never interpret a missing allowance on a newer envelope as a lifted cap. */
function rollingOnlySchema(response: Record<string, unknown>, snapshot: Record<string, unknown>): boolean {
  return (
    "rateLimitsByLimitId" in response &&
    !("rateLimitResetCredits" in response) &&
    "credits" in snapshot &&
    "planType" in snapshot &&
    !("spendControlReached" in snapshot)
  );
}

/** An account report replaces all its meters together. Each role keeps
 * its history, even when both windows have the same duration. */
export const normalizeCodexRateLimits: LimitsNormalizer = (body, at) => {
  const response = parseJsonRecord(body);
  if (!response) return null;
  const snapshot = appServerSnapshot(response);
  if (!snapshot) return null;

  const primary = appServerWindow(snapshot.primary);
  const secondary = appServerWindow(snapshot.secondary);
  if (primary === undefined || secondary === undefined) return null;
  const legacy = snapshot.individualLimit === undefined && rollingOnlySchema(response, snapshot);
  if (legacy && !primary && !secondary) return null;
  const plan = legacy ? null : planAllowanceWindow(snapshot.individualLimit);
  if (plan === undefined) return null;

  const windows = [
    metered(primary, "primary"),
    metered(secondary, "secondary"),
    metered(plan, "individualLimit"),
  ].filter((window): window is UsageWindow => window !== null);
  return reportedLimits(windows, at);
};

/** A count, or 0 for anything that is not one. */
function count(value: unknown): number {
  const counted = asFiniteNumber(value);
  return counted !== undefined && counted > 0 ? counted : 0;
}

/**
 * One codex response's `usage` in the canonical classes.
 *
 * Codex counts its input the OpenAI way, WITH the cached prefix and the
 * cache writes in it: the fresh input is what remains of `input_tokens`
 * after both. Its output already holds the reasoning, which it states as a
 * share of it.
 */
function codexTokens(usage: Record<string, unknown>): CallTokens {
  const cacheRead = count(usage.cached_input_tokens);
  const cacheWrite = count(usage.cache_write_input_tokens);
  return {
    input: Math.max(0, count(usage.input_tokens) - cacheRead - cacheWrite),
    cacheRead,
    cacheWrite,
    output: count(usage.output_tokens),
    reasoning: count(usage.reasoning_output_tokens),
  };
}

/** One `token_usage_record` as its call — none without its id, its usage,
 * its time or the model the turn ran on. */
function codexCall(carried: CarriedRecord): UsageCall | null {
  const id = asNonEmptyString(carried.record["payload.response_id"]);
  const usage = carried.record["payload.usage"];
  const model = carried.context ? asNonEmptyString(carried.context["payload.model"]) : undefined;
  if (!id || !isJsonRecord(usage) || !model || carried.at === undefined) return null;
  return { id, at: carried.at, provider: "openai", model, tokens: codexTokens(usage) };
}

// Codex excludes the fixed system prompt and tool instructions from the
// percentage shown in its status line. Keep this formula byte-for-byte in
// step with TokenUsage::percent_of_context_window_remaining in codex-cli:
// normalize both sides by the baseline, round remaining, then invert.
const CODEX_BASELINE_TOKENS = 12_000;

function contextUsedPct(inContext: number, contextWindow: number): number {
  if (contextWindow <= CODEX_BASELINE_TOKENS) return 100;

  const effectiveWindow = contextWindow - CODEX_BASELINE_TOKENS;
  const used = Math.max(0, inContext - CODEX_BASELINE_TOKENS);
  const remaining = Math.max(0, effectiveWindow - used);
  const remainingPct = Math.round(
    clampPercent((remaining / effectiveWindow) * 100),
  );
  return clampPercent(100 - remainingPct);
}

/** A session can repeat the previous plan's limits after a plan change.
 * Only account/rateLimits/read states the account's current windows. */
export const normalizeCodexRollout: UsageNormalizer = (payload, at) => {
  const carried = carriedRecord(payload);
  if (!carried) return null;
  const { record } = carried;

  // A dotted `keep` arrives as a dotted KEY — what was asked for, under the
  // name it was asked for.
  if (record.type === "token_usage_record") {
    const call = codexCall(carried);
    return { account: null, pane: null, calls: call ? [call] : [] };
  }
  const spawned = asNonEmptyString(record["payload.new_thread_id"]);
  if (spawned) {
    return { account: null, pane: null, links: [spawned] };
  }
  if (record["payload.type"] !== "token_count") return null;

  const windowTokens = asFiniteNumber(record["payload.info.model_context_window"]);
  // Only the last call measures occupancy. A fork inherits the running totals.
  const inContext = asFiniteNumber(record["payload.info.last_token_usage.total_tokens"]);
  const pane: PaneUsage = {
    agent: "codex",
    ...(inContext !== undefined && inContext >= 0
      ? {
          context: {
            usedTokens: inContext,
            ...(windowTokens !== undefined && windowTokens > 0
              ? { usedPct: contextUsedPct(inContext, windowTokens), windowTokens }
              : {}),
          },
        }
      : {}),
    reportedAt: at,
  };

  return { account: null, pane };
};
