import { isJsonRecord } from "@keepdeck/plugin-api";
import type { UsageWindow } from "./usage";
import { HOUR_MS, DAY_MS } from "./time";

/**
 * The provider-report journal — the forecast's data. Every accepted account
 * report appends one record per window, so pace can be computed from
 * history instead of a single snapshot. Records are keyed by the window's
 * IDENTITY (agent + length + scope) and segmented by window INSTANCE: a
 * pace must never be computed across a reset.
 */

export interface WindowReport {
  agent: string;
  /** The window's identity within the agent — length and scope verbatim;
   * null length is a real value (plan/quota windows). */
  windowMinutes: number | null;
  scope?: string;
  usedPct: number;
  reportedAt: number;
  resetsAt: number | null;
  /** Disambiguates same-tuple windows within one account report (codex's
   * duration-less pair); present only when the tuple is duplicated. */
  ordinal?: number;
  /** The pane whose claim the account held at capture — diagnostic only,
   * never part of the window's identity. Without it a series cannot say
   * which pane fed it a bad point (the stale-limits sawtooth could not be
   * pinned to a pane from the journal). Absent on older records and on
   * claims no pane made (polls, the restored cache). */
  sourcePaneId?: string;
}

/** One journal key per window identity. The (length, scope) tuple alone is
 * NOT unique — codex reports several duration-less account windows — so
 * keys are minted for a whole account report at once: duplicates gain an
 * ordinal by report order, unique tuples keep the bare key (existing
 * journals stay valid). THE one composer of the tuple; row ids build on it. */
export function windowReportKey(
  agent: string,
  window: Pick<UsageWindow, "windowMinutes" | "scope">,
): string {
  return `${agent}\0${window.windowMinutes ?? "?"}\0${window.scope ?? ""}`;
}

/** Keys for every window of one account report, by object identity — the
 * writer and both read surfaces must derive keys from the SAME window list
 * (an account's own report order), never from a re-sorted view. Assumes
 * each element is a distinct object — every producer builds fresh window
 * literals; an aliased element would collapse onto one key. */
export interface AccountWindowKey {
  key: string;
  /** Ordinal among same-tuple windows of this report, ALWAYS minted — a
   * conditional ordinal reset a window's history whenever its tuple's
   * duplicate count changed. Positional by nature: identity survives any
   * change that keeps the surviving windows' order a stable prefix. */
  ordinal: number;
}

export function accountWindowKeys(
  agent: string,
  windows: readonly UsageWindow[],
): Map<UsageWindow, AccountWindowKey> {
  const seen = new Map<string, number>();
  const keys = new Map<UsageWindow, AccountWindowKey>();
  for (const window of windows) {
    const base = windowReportKey(agent, window);
    const ordinal = seen.get(base) ?? 0;
    seen.set(base, ordinal + 1);
    keys.set(window, { key: `${base}\0${ordinal}`, ordinal });
  }
  return keys;
}

/** The key a STORED record files under — the same rule accountWindowKeys
 * minted at write time, reconstructed from the record alone (records
 * written before ordinals existed file as ordinal 0). */
export function storedReportKey(report: WindowReport): string {
  return `${windowReportKey(report.agent, report)}\0${report.ordinal ?? 0}`;
}

/** A frozen empty series — the shared fallback for surfaces whose journal
 * has nothing for a key (stable identity, memo-safe). */
export const NO_REPORTS: readonly WindowReport[] = [];

/** Records worth writing: a change in usage or reset instant, or a slow
 * heartbeat so "the pace is ~zero" stays a fresh fact, not a stale guess.
 * Everything else is statusline chatter. */
export const HEARTBEAT_MS = 5 * 60_000;

/** The smallest usage the journal treats as real: a move worth writing, and
 * the first reading that counts as spend. Anything under it is the residue
 * of count division, not consumption. */
export const SIGNIFICANT_PCT = 0.1;

export function shouldRecord(
  last: WindowReport | undefined,
  next: WindowReport,
): boolean {
  if (!last) return true;
  if (next.reportedAt <= last.reportedAt) return false;
  if (Math.abs(next.usedPct - last.usedPct) >= SIGNIFICANT_PCT) return true;
  if ((next.resetsAt ?? null) !== (last.resetsAt ?? null)) return true;
  return next.reportedAt - last.reportedAt >= HEARTBEAT_MS;
}

/** Forward reset movement beyond this is a NEW window instance; anything
 * smaller is reporting jitter. Shared by the journal's segmentation and
 * the exhaustion alarm's re-arm rule, so "same instance" can never fork. */
export const INSTANCE_JUMP_MS = 60_000;

/**
 * The current segment: everything since the last instance boundary and the
 * first spend after it — the only span a pace may be computed over.
 *
 * A window instance IS its reset instant, so that is what says the window
 * turned over. A drop in `usedPct` used to say it too, and that was wrong in
 * a way that inverted the verdict: the reporter sends whole percents, one
 * spurious low reading lands between two honest ones with the reset instant
 * UNCHANGED, and the segment restarted at the outlier. The climb back to the
 * true level then read as burn. Measured on a real journal — a lone `8`
 * between two `19`s — the pace came out 1.42 %/min against an actual
 * 0.16 %/min, and a window with three and a half hours of headroom was
 * announced as running out in forty minutes.
 *
 * Failure direction, deliberately: if a provider reports a genuine reset but
 * lags its `resetsAt`, the boundary is missed and the pace across the drop
 * goes negative — which `windowForecast` treats as a journal contradicting
 * itself and refuses to project from, rather than dressing up as an answer.
 */
/**
 * THE instance-boundary rule, in one place — did the window turn over between
 * these two readings?
 *
 * `dropPct` is the only dial: how deep a fall counts as a refill when there is
 * no reset instant to go by. The journal wants every dip it can see (1pp); the
 * exhaustion alarm wants a coarser one (5pp) because it compares across panes,
 * where small corrections are ordinary. That difference is REAL, so it is a
 * parameter — and making it a parameter is what keeps the rule itself from
 * being written twice and drifting, which is exactly what had happened.
 */
export function instanceChanged(
  prev: Pick<WindowReport, "usedPct" | "resetsAt" | "reportedAt">,
  next: Pick<WindowReport, "usedPct" | "resetsAt" | "reportedAt" | "windowMinutes">,
  dropPct: number,
): boolean {
  const { resetsAt: prevReset } = prev;
  const { resetsAt: nextReset } = next;
  if (prevReset !== null && nextReset !== null) {
    // Both sides know when they end, so the reset instant answers it outright
    // and a fall is noise. Forward movement only: a reset that appears to move
    // BACKWARD is a correction, not a turnover. And only once the old instance
    // is OVER: a live window cannot move its own end. Codex's windows start
    // on first use, and until then every poll reports 0% ending one window
    // length after the request — a reset that walks forward with the clock.
    // Each step read as a new instance, cutting a dormant window into
    // minute-long pieces (5 cuts in one real week, none of them a reset).
    //
    // Before the old end, a reset that LEAPS ahead of the clock by more
    // than half its window is still a turnover — the next window's end,
    // which lies a whole window on: a poll is stamped when it was sent, and
    // one sent a moment before the reset answers with the next window; read
    // as the same instance, a month's tail paced the next month. A dormant
    // window's end walks with the clock, step for step, and a live one's
    // correction is a fraction of it.
    const jump = nextReset - prevReset;
    if (jump <= INSTANCE_JUMP_MS) return false;
    if (prevReset <= next.reportedAt) return true;
    return next.windowMinutes !== null && jump - (next.reportedAt - prev.reportedAt) > (next.windowMinutes * 60_000) / 2;
  }
  // No reset instant on one side — the fall is the only evidence there is.
  return next.usedPct < prev.usedPct - dropPct;
}

/** The journal's own dip tolerance: the reporters send whole percents, so a
 * single point of wobble is quantisation, not a refill. */
export const SEGMENT_DROP_PCT = 1;

/** A window's journal cut into its instances, oldest first — at every
 * boundary [`instanceChanged`] finds, with the journal's own dip tolerance.
 * THE one cut: the pace reads the last instance, the Limits chart the ones
 * before it. */
export function windowInstances(
  reports: readonly WindowReport[],
): WindowReport[][] {
  const instances: WindowReport[][] = [];
  reports.forEach((report, index) => {
    if (index === 0 || instanceChanged(reports[index - 1], report, SEGMENT_DROP_PCT)) {
      instances.push([]);
    }
    instances[instances.length - 1].push(report);
  });
  return instances;
}

export function currentSegment(
  reports: readonly WindowReport[],
  window: Pick<UsageWindow, "startsAt">,
): WindowReport[] {
  // A window that states where it began owns no reading from before then,
  // whatever instance the cut below filed it in: a poll sent before a reset
  // and answered after it stamps the new window's first reading before the
  // old reset, the cut misses the turnover, and the old window's readings
  // ride in the new one's segment — a month's tail paced the next month.
  // Only a STATED start: one derived from the length is no statement — a
  // dormant codex window re-mints its reset with every poll, and cutting
  // there would leave it a single reading.
  const from = window.startsAt;
  const own = from === undefined ? reports : reports.filter((report) => report.reportedAt >= from);
  const instances = windowInstances(own);
  const start = own.length - (instances[instances.length - 1]?.length ?? 0);
  // The trajectory begins at the first spend, not at the boundary. A window
  // that waits for first use journals a zero every heartbeat until then, and
  // hours of them dragged the pace an order of magnitude low (a run-out read
  // as "lasts") and flattened most of the burn axis. A segment with no spend
  // at all stays whole: that IS the idle answer. Interior zeros stay too —
  // they are real time at a real level.
  const firstSpend = own.findIndex(
    (report, index) => index >= start && report.usedPct >= SIGNIFICANT_PCT,
  );
  return own.slice(firstSpend === -1 ? start : firstSpend);
}

/** Retention per key: about 1.5 window lengths (a full instance plus room
 * for the previous one), clamped so plan windows and month windows stay
 * bounded. */
function reportKeepMs(windowMinutes: number | null): number {
  if (windowMinutes === null) return 7 * DAY_MS;
  const span = windowMinutes * 60_000 * 1.5;
  return Math.min(Math.max(span, 6 * HOUR_MS), 45 * DAY_MS);
}

/** Room for the changes between heartbeats — usage steps, reset moves. */
const CHANGE_HEADROOM = 4_000;

/** The entry cap per key, a backstop against a chattering reporter that
 * must never bite a steady one: a heartbeat for every interval the key
 * retains, plus room for the changes between them. One flat 4000 cut a
 * month polled around the clock at about two weeks — the chart lost the
 * month's first half. */
function reportCap(windowMinutes: number | null): number {
  return Math.ceil(reportKeepMs(windowMinutes) / HEARTBEAT_MS) + CHANGE_HEADROOM;
}

/** True while a record is inside its own retention horizon (and not
 * future-stamped) — the writer refuses dead-on-arrival records with it,
 * and pruneReports drops what ages past it. */
export function reportAlive(report: WindowReport, now: number): boolean {
  return (
    now - report.reportedAt <= reportKeepMs(report.windowMinutes) &&
    report.reportedAt - now <= 60_000
  );
}

export function pruneReports(
  reports: readonly WindowReport[],
  now: number,
): WindowReport[] {
  // reportAlive also heals future-stamped records (clock skew before the
  // writer's clamp existed, or a hand-edited file): one would block every
  // later write via the replay guard forever.
  const kept = reports.filter((report) => reportAlive(report, now));
  const cap = reportCap(kept[0]?.windowMinutes ?? null);
  return kept.slice(Math.max(0, kept.length - cap));
}

/* ---- wire codec: one JSON line per record, tolerant on read ----------- */

export function encodeWindowReport(report: WindowReport): string {
  return JSON.stringify(report);
}

export function decodeWindowReport(line: string): WindowReport | null {
  let value: unknown;
  try {
    value = JSON.parse(line);
  } catch {
    return null;
  }
  if (!isJsonRecord(value)) return null;
  const raw = value;
  if (typeof raw.agent !== "string" || raw.agent === "") return null;
  if (typeof raw.usedPct !== "number" || !Number.isFinite(raw.usedPct)) {
    return null;
  }
  if (
    typeof raw.reportedAt !== "number" ||
    !Number.isFinite(raw.reportedAt) ||
    raw.reportedAt <= 0
  ) {
    return null;
  }
  const windowMinutes =
    typeof raw.windowMinutes === "number" && Number.isFinite(raw.windowMinutes)
      ? raw.windowMinutes
      : null;
  const resetsAt =
    typeof raw.resetsAt === "number" && Number.isFinite(raw.resetsAt)
      ? raw.resetsAt
      : null;
  return {
    agent: raw.agent,
    windowMinutes,
    ...(typeof raw.scope === "string" && raw.scope !== ""
      ? { scope: raw.scope }
      : {}),
    usedPct: Math.min(100, Math.max(0, raw.usedPct)),
    reportedAt: raw.reportedAt,
    resetsAt,
    ...(typeof raw.ordinal === "number" &&
    Number.isInteger(raw.ordinal) &&
    raw.ordinal >= 0
      ? { ordinal: raw.ordinal }
      : {}),
    ...(typeof raw.sourcePaneId === "string" && raw.sourcePaneId !== ""
      ? { sourcePaneId: raw.sourcePaneId }
      : {}),
  };
}
