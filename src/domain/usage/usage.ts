import { isObjectLike } from "../json";
import { accountWindowKeys, windowReportKey } from "./reportJournal";
import { clampPercent, isJsonRecord, reportedLimits, type AccountUsage, type ApiActivity, type ExtraUsage, type NormalizedUsage, type PaneUsage, type UsagePart, type UsageWindow } from "@keepdeck/plugin-api";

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

/** One provider's account as the host holds it — one state, folded,
 * published and kept together: its windows, each with when it was read
 * (`readAt`, when older than the account's newest report), and when its
 * set of windows was last stated whole. */
export interface AccountState {
  account: AccountUsage;
  /** When the set of windows was last stated whole; -Infinity before any
   * whole statement. */
  statedAt: number;
}

/** A report as account state: a whole report states its set of windows as
 * of its time, a partial one states none. */
export function reportState(report: AccountUsage): AccountState {
  const partial = report.kind === "reported" && report.partial === true;
  return { account: report, statedAt: partial ? -Infinity : report.reportedAt };
}

/**
 * Freshest-wins, window by window, between two account states — a live
 * report ([`reportState`]) or a restored one alike, so the order they
 * arrive in decides nothing.
 * - A window both name keeps the fresher reading, by each one's own read
 *   time; ties keep the incumbent.
 * - A window only the account holds goes when the other states the set
 *   of windows AFTER that window was read; otherwise it stands.
 * - A window only the other names joins when it was read after the
 *   account's last whole statement — a late reading cannot bring back
 *   what a newer statement removed.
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
export function foldAccount(current: AccountState | undefined, incoming: AccountState): AccountState {
  const statedAt = Math.max(current?.statedAt ?? -Infinity, incoming.statedAt);
  const theirs = incoming.account;
  if (!current || current.account.kind !== "reported" || theirs.kind !== "reported") {
    if (current && theirs.reportedAt <= current.account.reportedAt) return restated(current, current.account, statedAt);
    // An account is never partial — a report is.
    return { account: theirs.kind === "reported" ? withoutPartial(theirs) : theirs, statedAt };
  }
  const ours = current.account;
  const stating = incoming.statedAt > -Infinity;
  const held = kindCounts(ours.windows);
  const sent = kindCounts(theirs.windows);
  const named = new Map(
    [...accountWindowKeys("", theirs.windows)]
      .filter(([window]) => {
        const kind = windowReportKey("", window);
        return stating || !held.has(kind) || held.get(kind) === sent.get(kind);
      })
      .map(([window, entry]) => [entry.key, window]),
  );
  const read: { window: UsageWindow; readAt: number }[] = [];
  for (const [window, { key }] of accountWindowKeys("", ours.windows)) {
    const readAt = windowReadAt(ours, window);
    const fresh = named.get(key);
    named.delete(key);
    if (fresh) {
      const freshAt = windowReadAt(theirs, fresh);
      read.push(freshAt > readAt ? { window: fresh, readAt: freshAt } : { window, readAt });
    } else if (incoming.statedAt <= readAt) {
      read.push({ window, readAt });
    }
  }
  for (const fresh of named.values()) {
    const freshAt = windowReadAt(theirs, fresh);
    if (freshAt > current.statedAt) read.push({ window: fresh, readAt: freshAt });
  }
  const extra = foldExtraUsage(ours, theirs, incoming.statedAt, current.statedAt);
  const reportedAt = Math.max(ours.reportedAt, theirs.reportedAt);
  const unchanged =
    reportedAt === ours.reportedAt &&
    extra?.extraUsage === ours.extraUsage &&
    read.length === ours.windows.length &&
    read.every((entry, index) => entry.window === ours.windows[index]);
  if (unchanged) return restated(current, ours, statedAt);
  const { extraUsage: _extraUsage, ...newest } = withoutPartial(theirs.reportedAt > ours.reportedAt ? theirs : ours);
  const windows = read.map(({ window, readAt }) => stamped(window, readAt, reportedAt));
  return {
    account: {
      ...newest,
      windows,
      reportedAt,
      ...(extra ? { extraUsage: stamped(extra.extraUsage, extra.readAt, reportedAt) } : {}),
    },
    statedAt,
  };
}

/** A reading held in an account reported at `reportedAt`: with its own
 * time when that is older, without one when it is the account's. */
function stamped<T extends { readAt?: number }>(reading: T, readAt: number, reportedAt: number): Omit<T, "readAt"> & { readAt?: number } {
  const { readAt: _readAt, ...rest } = reading;
  return readAt < reportedAt ? { ...rest, readAt } : rest;
}

/** The account's Extra Usage after a fold — one more reading, by a
 * window's rules: named by both, the fresher reading; held alone, it goes
 * once a whole statement newer than its reading leaves it out; sent alone,
 * it joins when read after the account was last stated whole. */
function foldExtraUsage(
  ours: Extract<AccountUsage, { kind: "reported" }>,
  theirs: Extract<AccountUsage, { kind: "reported" }>,
  incomingStatedAt: number,
  currentStatedAt: number,
): { extraUsage: ExtraUsage; readAt: number } | null {
  const held = ours.extraUsage && { extraUsage: ours.extraUsage, readAt: ours.extraUsage.readAt ?? ours.reportedAt };
  const sent = theirs.extraUsage && { extraUsage: theirs.extraUsage, readAt: theirs.extraUsage.readAt ?? theirs.reportedAt };
  if (held && sent) return sent.readAt > held.readAt ? sent : held;
  if (held) return incomingStatedAt <= held.readAt ? held : null;
  if (sent) return sent.readAt > currentStatedAt ? sent : null;
  return null;
}

/** The same state when nothing moved — its identity is how the host knows
 * there is nothing to publish. */
function restated(current: AccountState, account: AccountUsage, statedAt: number): AccountState {
  return statedAt === current.statedAt && account === current.account ? current : { account, statedAt };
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

/** Serialize the account states for the cache file — each account with
 * when its set of windows was last stated whole (null before any). */
export function serializeUsageCache(states: ReadonlyMap<string, AccountState>): string {
  return JSON.stringify({
    version: USAGE_CACHE_VERSION,
    accounts: Object.fromEntries(
      [...states].map(([provider, { account, statedAt }]) => [
        provider,
        { ...account, statedAt: Number.isFinite(statedAt) ? statedAt : null },
      ]),
    ),
  });
}

function readWindow(value: unknown): { window: UsageWindow } | null {
  if (!isObjectLike(value)) return null;
  const raw = value;
  if (typeof raw.usedPct !== "number" || !Number.isFinite(raw.usedPct)) return null;
  return {
    window: {
      usedPct: clampPercent(raw.usedPct),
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
      ...readParts(raw.parts),
    },
  };
}

/** A cached account's Extra Usage, or undefined when it has none or it does
 * not read — the account's windows stand either way. An entry written
 * before the field existed has none. */
function readExtraUsage(value: unknown): ExtraUsage | undefined {
  if (!isObjectLike(value)) return undefined;
  const amount = (field: unknown) => (typeof field === "number" && Number.isFinite(field) ? field : undefined);
  const usedThisMonth = amount(value.usedThisMonth);
  const monthlyCap = value.monthlyCap === null ? null : amount(value.monthlyCap);
  if (typeof value.currency !== "string" || value.currency === "" || usedThisMonth === undefined || monthlyCap === undefined) {
    return undefined;
  }
  const balance = amount(value.balance);
  const readAt = amount(value.readAt);
  return {
    currency: value.currency,
    usedThisMonth,
    monthlyCap,
    ...(balance !== undefined ? { balance } : {}),
    ...(readAt !== undefined ? { readAt } : {}),
  };
}

/** Where a cached window's use went: a part that does not read is dropped
 * alone, and an entry written before the field existed has none. */
function readParts(value: unknown): { parts?: UsagePart[] } {
  if (!Array.isArray(value)) return {};
  const parts = value.flatMap((part): UsagePart[] =>
    isObjectLike(part) &&
    typeof part.name === "string" &&
    part.name !== "" &&
    typeof part.usedPct === "number" &&
    Number.isFinite(part.usedPct)
      ? [{ name: part.name, usedPct: clampPercent(part.usedPct) }]
      : [],
  );
  return parts.length > 0 ? { parts } : {};
}

/** Tolerant read of a cache file: entries that don't parse are dropped
 * individually — a damaged cache costs stale chips, never a boot. Only
 * `reported` accounts are kept (the cache exists to fill the bar). */
export function hydrateUsageCache(json: string): Map<string, AccountState> {
  const out = new Map<string, AccountState>();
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
    // An account with no limits is a state like any other — a capped month
    // lifted, an uncapped member — and when it was stated so is what keeps
    // a replayed reading from bringing the old cap back. Only a list that
    // had entries and lost them all is damage.
    if (windows.length === 0 && e.windows.length > 0) continue;
    // Null: never stated whole. Absent: an entry written before the time
    // was kept, as whole as its newest report — what a restart assumed then.
    const statedAt =
      e.statedAt === null
        ? -Infinity
        : typeof e.statedAt === "number" && Number.isFinite(e.statedAt)
          ? Math.min(e.statedAt, e.reportedAt)
          : e.reportedAt;
    const extraUsage = readExtraUsage(e.extraUsage);
    out.set(provider, { account: reportedLimits(windows, e.reportedAt, extraUsage ? { extraUsage } : {}), statedAt });
  }
  return out;
}
