import { isObjectLike } from "../json";
import { accountWindowKeys, placeableWindows, usableMeter, windowReportKey, type AccountWindowKey, type WindowReport } from "./reportJournal";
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

/** When a reading of a reported account — a window, its Extra Usage — was
 * read: the account's report, or earlier for one a partial report left
 * alone. */
export function windowReadAt(
  account: { reportedAt: number },
  reading: { readAt?: number },
): number {
  return reading.readAt ?? account.reportedAt;
}

/** What the instance rule knows of a window as seen `now`: the earliest its
 * provider can have looked, and how long after that it still can have
 * ([`UsageWindow.readBy`]). THE one view of a reading's timing — the journal
 * and the exhaustion alarm judge a turnover by the same one.
 * - Nothing is read after `now`: a stamp the clock has not reached (a cache
 *   written before the clock moved back) is taken as now.
 * - Read by a moment before its stamp — a session's reading the host admits
 *   by its receipt — it was read then.
 * - No flight for a window whose timing was never kept. */
export function windowObservation(
  account: { reportedAt: number },
  window: Pick<UsageWindow, "readAt" | "readBy">,
  now: number,
): Pick<WindowReport, "reportedAt" | "flightMs"> {
  const stamp = Math.min(windowReadAt(account, window), now);
  if (window.readBy === undefined) return { reportedAt: stamp };
  const readBy = Math.min(window.readBy, now);
  const reportedAt = Math.min(stamp, readBy);
  return { reportedAt, flightMs: readBy - reportedAt };
}

/** A report as the host takes it in: each window with the latest moment its
 * provider can have read it — `readBy`, the answer's arrival for a reading
 * the host asked for; otherwise the reading's own time. */
export function observed(account: AccountUsage, readBy?: number): AccountUsage {
  if (account.kind !== "reported") return account;
  return {
    ...account,
    windows: account.windows.map((window) => ({ ...window, readBy: readBy ?? windowReadAt(account, window) })),
  };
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
 * A window naming its meter is that meter's, whatever its length or scope
 * — a newer reading replaces it even when its metadata moved. One naming
 * none is told from its likes (same length and scope) by its order among
 * them. The form of a report never retires a reading: a window held by
 * order beside new meters goes as any other, once a whole statement newer
 * than it leaves it out — a cache from before its plugin named meters
 * stands beside them until then.
 *
 * A partial report changes only what it can match: a metered window waits
 * beside an account held wholly by order (one cached before its plugin
 * named meters could be it); a window told by order is matched where both
 * hold as many of its kind so told — naming the second of two, it would be
 * taken for the first. The rest waits for a whole report.
 */
export function foldAccount(current: AccountState | undefined, report: AccountState): AccountState {
  const incoming = placed(report);
  const statedAt = Math.max(current?.statedAt ?? -Infinity, incoming.statedAt);
  const theirs = incoming.account;
  if (!current || current.account.kind !== "reported" || theirs.kind !== "reported") {
    if (current && theirs.reportedAt <= current.account.reportedAt) return restated(current, current.account, statedAt);
    // An account is never partial — a report is.
    return { account: theirs.kind === "reported" ? withoutPartial(theirs) : theirs, statedAt };
  }
  const ours = current.account;
  const stating = incoming.statedAt > -Infinity;
  const heldKeys = accountWindowKeys("", ours.windows);
  const sentKeys = accountWindowKeys("", theirs.windows);
  const held = positionalCounts(heldKeys);
  const sent = positionalCounts(sentKeys);
  const holdsMeters = [...heldKeys.values()].some((entry) => entry.meter !== undefined);
  const matched = (window: UsageWindow, entry: AccountWindowKey): boolean => {
    if (stating) return true;
    if (entry.meter !== undefined) return holdsMeters || held.size === 0;
    const kind = windowReportKey("", window);
    return !held.has(kind) || held.get(kind) === sent.get(kind);
  };
  const named = new Map(
    [...sentKeys].filter(([window, entry]) => matched(window, entry)).map(([window, entry]) => [rosterKey(entry), window]),
  );
  const keep = <T>(held: Reading<T> | null, sent: Reading<T> | null) =>
    reconcileReading(held, sent, incoming.statedAt, current.statedAt);
  const read: Reading<UsageWindow>[] = [];
  for (const [window, entry] of heldKeys) {
    const key = rosterKey(entry);
    const fresh = named.get(key);
    named.delete(key);
    const kept = keep({ value: window, readAt: windowReadAt(ours, window) }, fresh ? { value: fresh, readAt: windowReadAt(theirs, fresh) } : null);
    if (kept) read.push(kept);
  }
  for (const fresh of named.values()) {
    const kept = keep(null, { value: fresh, readAt: windowReadAt(theirs, fresh) });
    if (kept) read.push(kept);
  }
  const extra = keep(
    ours.extraUsage ? { value: ours.extraUsage, readAt: windowReadAt(ours, ours.extraUsage) } : null,
    theirs.extraUsage ? { value: theirs.extraUsage, readAt: windowReadAt(theirs, theirs.extraUsage) } : null,
  );
  const reportedAt = Math.max(ours.reportedAt, theirs.reportedAt);
  const unchanged =
    reportedAt === ours.reportedAt &&
    extra?.value === ours.extraUsage &&
    read.length === ours.windows.length &&
    read.every((entry, index) => entry.value === ours.windows[index]);
  if (unchanged) return restated(current, ours, statedAt);
  const { extraUsage: _extraUsage, ...newest } = withoutPartial(theirs.reportedAt > ours.reportedAt ? theirs : ours);
  const windows = read.map(({ value, readAt }) => stamped(value, readAt, reportedAt));
  return {
    account: {
      ...newest,
      windows,
      reportedAt,
      ...(extra ? { extraUsage: stamped(extra.value, extra.readAt, reportedAt) } : {}),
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

/** One reading an account holds — a window, its Extra Usage — and when it
 * was read. */
interface Reading<T> {
  value: T;
  readAt: number;
}

/** What a fold keeps of one reading — THE rule for every reading of an
 * account: named by both, the fresher; held alone, kept until a whole
 * statement newer than it leaves it out; sent alone, taken when read after
 * the account was last stated whole. Null: the account no longer has it. */
function reconcileReading<T>(
  held: Reading<T> | null,
  sent: Reading<T> | null,
  incomingStatedAt: number,
  currentStatedAt: number,
): Reading<T> | null {
  if (held && sent) return sent.readAt > held.readAt ? sent : held;
  if (held) return incomingStatedAt <= held.readAt ? held : null;
  if (sent) return sent.readAt > currentStatedAt ? sent : null;
  return null;
}

/** A report as the host can place it ([`placeableWindows`]): one that
 * dropped a window no longer states the whole set of them — partial, like
 * a plugin's report of what it could not read. */
function placed(report: AccountState): AccountState {
  const { account } = report;
  const windows = account.kind === "reported" ? placeableWindows(account.windows) : null;
  if (account.kind !== "reported" || windows === null) return report;
  return { account: { ...account, windows, partial: true }, statedAt: -Infinity };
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

/** How many windows of each length and scope are told by their order. */
function positionalCounts(keys: ReadonlyMap<UsageWindow, AccountWindowKey>): Map<string, number> {
  const counts = new Map<string, number>();
  for (const [window, entry] of keys) {
    if (entry.ordinal === undefined) continue;
    const kind = windowReportKey("", window);
    counts.set(kind, (counts.get(kind) ?? 0) + 1);
  }
  return counts;
}

/** Which window of the account a window is: its meter's, whatever its
 * length or scope, or its kind's by order. */
function rosterKey(entry: AccountWindowKey): string {
  return entry.meter === undefined ? entry.key : `=${entry.meter}`;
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
  // A meter that does not read names no window the host can place.
  if (raw.meter !== undefined && !usableMeter(raw.meter)) return null;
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
      // Its identity, when its plugin named one — an entry written before
      // the field existed is told by its order, as it was then.
      ...(usableMeter(raw.meter) ? { meter: raw.meter } : {}),
      // When a window a partial report left alone was read — an entry
      // written before the field existed is as old as its account.
      ...(typeof raw.readAt === "number" && Number.isFinite(raw.readAt)
        ? { readAt: raw.readAt }
        : {}),
      // How late its provider can have read it — an entry written before
      // the field existed has none: its timing is not known.
      ...(typeof raw.readBy === "number" && Number.isFinite(raw.readBy)
        ? { readBy: raw.readBy }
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
    // A list that lost a window no longer states the set: the fold would
    // take the lost one for a window it left out.
    const statedAt =
      e.statedAt === null || windows.length < e.windows.length
        ? -Infinity
        : typeof e.statedAt === "number" && Number.isFinite(e.statedAt)
          ? Math.min(e.statedAt, e.reportedAt)
          : e.reportedAt;
    const extraUsage = readExtraUsage(e.extraUsage);
    out.set(provider, { account: reportedLimits(windows, e.reportedAt, extraUsage ? { extraUsage } : {}), statedAt });
  }
  return out;
}
