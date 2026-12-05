import { isObjectLike } from "../json";
import { accountWindowKeys, windowReportKey } from "./reportJournal";
import { isJsonRecord, reportedLimits, type AccountUsage, type ApiActivity, type NormalizedUsage, type PaneUsage, type UsageWindow } from "@keepdeck/plugin-api";

/**
 * Usage domain — the host-side rules over the usage contract. The TYPES and
 * the per-agent normalizers live with their owners: shapes in
 * `@keepdeck/plugin-api` (`context/usage.ts`), normalizers in each CLI
 * plugin (they own their CLI's payload schema, registered through the
 * agents contribution). What remains here is what no plugin may decide:
 * how reports COMBINE.
 *
 * Two facts with different owners, kept apart on purpose:
 *  - account-level rate-limit WINDOWS are per provider, not per pane —
 *    every pane of a provider reports the same account, so reports collapse
 *    freshest-wins, window by window ([`foldAccount`]);
 *  - PANE usage (context, tokens, cost) belongs to one live session, and
 *    partial reports complete each other ([`mergePaneUsage`]).
 *
 * Everything is runtime state (the `gitPositions` precedent) — none of it
 * is persisted into deck.json. Time is always injected so the functions
 * stay pure and testable.
 */

export type {
  AccountUsage,
  ApiActivity,
  NormalizedUsage,
  PaneUsage,
  TokenCounts,
  UsageNormalizer,
  UsageWindow,
} from "@keepdeck/plugin-api";

/** The newest report instant across accounts — what a live surface feeds
 * the wall clock's `atLeast`, so a report landing on a long-idle chip
 * never reads as stale against a clock that last ticked before it. */
export function latestReportedAt(accounts: Iterable<AccountUsage>): number {
  let latest = 0;
  for (const account of accounts) {
    latest = Math.max(latest, account.reportedAt);
  }
  return latest;
}

/** When a window of a reported account was read: the account's report, or
 * earlier for a window a partial report left alone. */
export function windowReadAt(
  account: { reportedAt: number },
  window: Pick<UsageWindow, "readAt">,
): number {
  return window.readAt ?? account.reportedAt;
}

/** An account report folded into the account: the account, and when its
 * set of windows was last stated whole. */
export interface AccountFold {
  account: AccountUsage;
  statedAt: number;
}

/**
 * Freshest-wins, window by window. Each window keeps its freshest reading
 * and when it was read (`readAt`, when older than the account's newest
 * report); ties keep the incumbent. A window a report does not name is gone
 * only when a WHOLE report read after it says so — a partial report leaves
 * it standing — and a window the account lacks joins only from a report
 * newer than the account's last whole statement, so a late report cannot
 * bring back what a newer one removed.
 *
 * Window by window, because the lanes race: a poll is stamped when it was
 * sent, and a session's event can land between the send and the answer.
 * Whole-account freshness then threw the poll away — and with it the only
 * reading of a monthly allowance, or its removal.
 *
 * Windows are told apart by length, scope and order among their likes. A
 * partial report naming a different number of one kind than the account
 * holds cannot say which of them it read — naming the second of two, it
 * would be taken for the first — so those of its windows wait for a report
 * that can.
 */
export function foldAccount(
  current: AccountUsage | undefined,
  statedAt: number,
  incoming: AccountUsage,
): AccountFold {
  const whole = incoming.kind !== "reported" || incoming.partial !== true;
  const at = incoming.reportedAt;
  if (!current || current.kind !== "reported" || incoming.kind !== "reported") {
    if (current && at <= current.reportedAt) return { account: current, statedAt };
    // An account is never partial — a report is.
    const account = incoming.kind === "reported" ? withoutPartial(incoming) : incoming;
    return { account, statedAt: whole ? Math.max(statedAt, at) : statedAt };
  }
  const held = kindCounts(current.windows);
  const sent = kindCounts(incoming.windows);
  const named = new Map(
    [...accountWindowKeys("", incoming.windows)]
      .filter(([window]) => {
        const kind = windowReportKey("", window);
        return whole || !held.has(kind) || held.get(kind) === sent.get(kind);
      })
      .map(([window, entry]) => [entry.key, window]),
  );
  const read: { window: UsageWindow; readAt: number }[] = [];
  for (const [window, { key }] of accountWindowKeys("", current.windows)) {
    const readAt = windowReadAt(current, window);
    const fresh = named.get(key);
    named.delete(key);
    if (at <= readAt) read.push({ window, readAt });
    else if (fresh) read.push({ window: fresh, readAt: windowReadAt(incoming, fresh) });
    else if (!whole) read.push({ window, readAt });
  }
  if (at > statedAt) {
    for (const fresh of named.values()) read.push({ window: fresh, readAt: windowReadAt(incoming, fresh) });
  }
  const nextStatedAt = whole ? Math.max(statedAt, at) : statedAt;
  const reportedAt = Math.max(current.reportedAt, at);
  const unchanged =
    reportedAt === current.reportedAt &&
    read.length === current.windows.length &&
    read.every((entry, index) => entry.window === current.windows[index]);
  if (unchanged) return { account: current, statedAt: nextStatedAt };
  const newest = withoutPartial(at > current.reportedAt ? incoming : current);
  const windows = read.map(({ window, readAt }) => {
    const { readAt: _readAt, ...rest } = window;
    return readAt < reportedAt ? { ...rest, readAt } : rest;
  });
  return { account: { ...newest, windows, reportedAt }, statedAt: nextStatedAt };
}

function withoutPartial<T extends { partial?: true }>(report: T): Omit<T, "partial"> {
  const { partial: _partial, ...account } = report;
  return account;
}

/** How many windows of each length and scope. */
function kindCounts(windows: readonly UsageWindow[]): Map<string, number> {
  const counts = new Map<string, number>();
  for (const window of windows) {
    const kind = windowReportKey("", window);
    counts.set(kind, (counts.get(kind) ?? 0) + 1);
  }
  return counts;
}

/**
 * May this report's account claim count? One step of a pane's API-activity
 * witness: the claim counts only when the pane's cumulative API counters
 * moved since the last report — the limits ride on API responses, so no
 * call means no new limits, however new the envelope.
 *
 * Why a witness and not a timestamp: claude's statusLine re-runs on a timer
 * and re-sends the SAME frozen limits, and the transcript mtime that used to
 * date them is touched hourly by claude's own housekeeping with no API call
 * behind it. A stale 67% stamped fresh sat between live 69%s — the sawtooth.
 *
 * - No baseline, or a different session: this becomes the baseline; the
 *   claim is unknown and held (the first sighting proves nothing).
 * - Both counters unchanged: an echo; held.
 * - Neither lower, one higher: activity; the claim counts.
 * - Either lower: the counters restarted (a restore, a same-id resume) or a
 *   report arrived out of order; held, and the lower pair becomes the
 *   baseline. A high-water mark would silence the pane until its new
 *   counters passed the old peak — hours, or never. The cost is that a
 *   re-sent newer pair counts once more, and that pair carries the NEWEST
 *   limits, so nothing stale gets through.
 * - No witness at all (`null`): held, baseline untouched.
 */
export function accountActivityStep(
  baseline: ApiActivity | undefined,
  next: ApiActivity | null,
): { baseline: ApiActivity | undefined; counts: boolean } {
  if (next === null) return { baseline, counts: false };
  if (!baseline || baseline.sessionId !== next.sessionId) {
    return { baseline: next, counts: false };
  }
  if (
    next.costUsd < baseline.costUsd ||
    next.apiDurationMs < baseline.apiDurationMs
  ) {
    return { baseline: next, counts: false };
  }
  if (
    next.costUsd === baseline.costUsd &&
    next.apiDurationMs === baseline.apiDurationMs
  ) {
    return { baseline, counts: false };
  }
  return { baseline: next, counts: true };
}

/**
 * The account claim one report may make, and the pane's witness after it.
 * A report that declares no gate passes through untouched. A gated claim
 * counts only behind fresh activity ([`accountActivityStep`]) and is then
 * dated by the host's receipt — the envelope's own times are exactly what
 * the gate distrusts. A replay witnesses nothing and leaves the witness be.
 */
export function gateAccountClaim(
  baseline: ApiActivity | undefined,
  usage: Pick<NormalizedUsage, "account" | "accountActivity">,
  delivery: { catchUp: boolean; receivedAt: number },
): { baseline: ApiActivity | undefined; account: AccountUsage | null } {
  if (usage.accountActivity === undefined) {
    return { baseline, account: usage.account };
  }
  if (delivery.catchUp) return { baseline, account: null };
  const step = accountActivityStep(baseline, usage.accountActivity);
  return {
    baseline: step.baseline,
    account:
      step.counts && usage.account
        ? { ...usage.account, reportedAt: delivery.receivedAt }
        : null,
  };
}

/** Merge a pane's usage across partial reports: kimi delivers its window
 * size (`llm.request`) and its occupancy (`usage.record`) as separate events
 * — neither may erase the other. Incoming fields win, the context bag merges
 * field-wise. A different agent or an explicitly different session replaces
 * wholesale; a lower sequence in the same session is an out-of-order
 * delivery and is ignored. Relies on builders OMITTING absent fields rather
 * than setting them undefined. */
export function mergePaneUsage(
  current: PaneUsage | undefined,
  incoming: PaneUsage,
): PaneUsage {
  if (!current || current.agent !== incoming.agent) return incoming;
  if (
    incoming.sessionId !== undefined &&
    current.sessionId !== incoming.sessionId
  ) {
    return incoming;
  }
  if (
    incoming.sequence !== undefined &&
    current.sequence !== undefined &&
    incoming.sequence < current.sequence
  ) {
    return current;
  }
  return mergePaneFields(current, incoming);
}

/** Whether two readings of a pane say the same thing, field by field. A
 * report that only restates what the pane already holds changes nothing,
 * and nothing downstream — the chips — should hear of it. An absent field
 * and one set to undefined are the same absence. */
export function samePaneUsage(left: PaneUsage, right: PaneUsage): boolean {
  return sameValue(left, right);
}

function sameValue(left: unknown, right: unknown): boolean {
  if (left === right) return true;
  if (!isJsonRecord(left) || !isJsonRecord(right)) return false;
  const keys = new Set([...Object.keys(left), ...Object.keys(right)]);
  for (const key of keys) {
    if (!sameValue(left[key], right[key])) return false;
  }
  return true;
}

/** Fill gaps from a replay without allowing stale disk state to overwrite a
 * live report. This is the same field-wise merge rule with the precedence
 * reversed; unlike live delivery, a replay from another agent is ignored. */
export function mergePaneReplay(
  current: PaneUsage,
  replay: PaneUsage,
): PaneUsage {
  if (current.agent !== replay.agent) return current;
  return mergePaneFields(replay, current);
}

function mergePaneFields(base: PaneUsage, overlay: PaneUsage): PaneUsage {
  const context =
    base.context || overlay.context
      ? { ...base.context, ...overlay.context }
      : undefined;
  // `reportedAt` travels with the payload it describes, like every other
  // field. It is tempting to take the max — an out-of-order delivery (Claude's
  // arm-time drain pushes the root transcript before each subagent's, and a
  // dialect's catch-up order is a fixed list of KINDS rather than a timestamp
  // sort) does walk it backwards. But this field answers WHEN THIS
  // OBSERVATION HAPPENED, not how fresh the pane is. A max would stamp a
  // stale payload with a fresh instant, and would let a replay win the one
  // field `mergePaneReplay` exists to keep it from winning. The reader that genuinely wants "newest" is the activity
  // witness, and it takes its own max over every report it sees.
  return { ...base, ...overlay, ...(context ? { context } : {}) };
}

/** The percentage a context bag amounts to, however it was reported. */
export function contextPct(
  context: PaneUsage["context"],
): number | undefined {
  if (!context) return undefined;
  if (context.usedPct !== undefined) return context.usedPct;
  if (
    context.usedTokens !== undefined &&
    context.windowTokens !== undefined &&
    context.windowTokens > 0
  ) {
    return Math.min(
      100,
      Math.max(0, (context.usedTokens / context.windowTokens) * 100),
    );
  }
  return undefined;
}

/** A window whose reset instant has passed is provably outdated — its
 * percentage describes the PREVIOUS window. The UI dims it instead of
 * lying confidently. */
export function windowExpired(
  window: { resetsAt: number | null },
  now: number,
): boolean {
  return window.resetsAt !== null && now >= window.resetsAt;
}

/* ---- The usage cache: last-known account snapshots across restarts ---- *
 * A cold-started bar showing NOTHING until each CLI happens to speak reads
 * as broken; the last session's windows, honestly aged (stale-dimmed,
 * "Updated Xh ago"), read as a dashboard. Pane usage deliberately does NOT
 * persist — sessions die with their panes. */

/** A reserved forward-compat stamp, WRITTEN but deliberately never read:
 * the tolerant per-entry reader below IS the migration mechanism while the
 * shape stays additive. If a future revision changes an entry's MEANING,
 * that is the moment to start gating on this field — do not assume the
 * reader already rejects mismatches. */
const USAGE_CACHE_VERSION = 1;

/** A cached account, and when its set of windows was last stated whole
 * ([`foldAccount`]) — kept beside it, so a restart does not move that time
 * up to the account's newest, possibly partial, report. */
export interface CachedAccount {
  account: AccountUsage;
  statedAt: number;
}

/** Serialize the account map, with each provider's whole-statement time,
 * for the cache file. */
export function serializeUsageCache(
  accounts: ReadonlyMap<string, AccountUsage>,
  statements: ReadonlyMap<string, number>,
): string {
  return JSON.stringify({
    version: USAGE_CACHE_VERSION,
    accounts: Object.fromEntries(
      [...accounts].map(([provider, account]) => {
        const statedAt = statements.get(provider);
        return [provider, statedAt !== undefined && Number.isFinite(statedAt) ? { ...account, statedAt } : account];
      }),
    ),
  });
}

function readWindow(value: unknown): { window: UsageWindow } | null {
  if (!isObjectLike(value)) return null;
  const raw = value;
  if (typeof raw.usedPct !== "number" || !Number.isFinite(raw.usedPct)) return null;
  return {
    window: {
      usedPct: Math.min(100, Math.max(0, raw.usedPct)),
      resetsAt:
        typeof raw.resetsAt === "number" && Number.isFinite(raw.resetsAt)
          ? raw.resetsAt
          : null,
      windowMinutes:
        typeof raw.windowMinutes === "number" && Number.isFinite(raw.windowMinutes)
          ? raw.windowMinutes
          : null,
      // Where its period began, when its plugin said — an entry written
      // before the field existed has none, and lies where its length puts it.
      ...(typeof raw.startsAt === "number" && Number.isFinite(raw.startsAt)
        ? { startsAt: raw.startsAt }
        : {}),
      ...(typeof raw.scope === "string" && raw.scope !== ""
        ? { scope: raw.scope }
        : {}),
      // When a window a partial report left alone was read — an entry
      // written before the field existed is as old as its account.
      ...(typeof raw.readAt === "number" && Number.isFinite(raw.readAt)
        ? { readAt: raw.readAt }
        : {}),
    },
  };
}

/** Tolerant read of a cache file: entries that don't parse are dropped
 * individually — a damaged cache costs stale chips, never a boot. Only
 * `reported` accounts are kept (the cache exists to fill the bar). */
export function hydrateUsageCache(json: string): Map<string, CachedAccount> {
  const out = new Map<string, CachedAccount>();
  let raw: unknown;
  try {
    raw = JSON.parse(json);
  } catch {
    return out;
  }
  if (!isObjectLike(raw)) return out;
  const accounts = raw.accounts;
  if (typeof accounts !== "object" || accounts === null) return out;
  for (const [provider, entry] of Object.entries(accounts)) {
    if (!isObjectLike(entry)) continue;
    const e = entry;
    if (e.kind !== "reported") continue;
    if (typeof e.reportedAt !== "number" || !Number.isFinite(e.reportedAt)) continue;
    if (!Array.isArray(e.windows)) continue;
    const windows = e.windows
      .map(readWindow)
      .filter((w): w is { window: UsageWindow } => w !== null)
      .map((w) => w.window);
    if (windows.length === 0) continue;
    // An entry written before the time was kept is as whole as its newest
    // report — what a restart assumed then.
    const statedAt =
      typeof e.statedAt === "number" && Number.isFinite(e.statedAt) ? Math.min(e.statedAt, e.reportedAt) : e.reportedAt;
    out.set(provider, { account: reportedLimits(windows, e.reportedAt), statedAt });
  }
  return out;
}
