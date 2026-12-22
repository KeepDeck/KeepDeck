/**
 * Usage contract — how a CLI plugin teaches KeepDeck to read its agent's
 * usage: rate-limit windows, token counts, context occupancy. The plugin
 * owns its CLI's payload SCHEMA (the normalizers below); the host owns the
 * transport (bridge envelopes, the native session-file tailer, the native
 * limit pollers) and the store/UI.
 *
 * Everything here is plain data in and plain data out, so a normalizer runs
 * identically in-process or across the external tier's RPC boundary.
 */
import { isJsonRecord, keyList } from "../json.ts";
import { CARRIED_RECORD, type TailLane, type TailWatch } from "./sessionTail.ts";

/** One provider rate-limit window, normalized across CLIs. Labels derive
 * from `windowMinutes` — NEVER from field position: codex plans disagree
 * about which window is primary. */
export interface UsageWindow {
  /** 0–100, share of the window consumed. */
  usedPct: number;
  /** Absolute reset instant, unix MILLISECONDS (null = the CLI didn't say).
   * Countdowns are computed client-side from this — an idle pane stops
   * reporting, the clock must keep ticking. */
  resetsAt: number | null;
  /** Where the current period began, unix MILLISECONDS — stated by a plugin
   * whose provider's period is not a fixed length back from its reset (a
   * calendar month: 28 to 31 days; a billing cycle). Absent, the period is
   * `windowMinutes` long. Where a window lies is [`windowBounds`]'. */
  startsAt?: number;
  /** The period's length in minutes ([`PERIOD_MINUTES`]: 300 = 5h, 10080 =
   * weekly, 43200 = monthly) — nominal for a calendar period: it names the
   * window, keys its history and paces its forecast; a month of 31 days is
   * still 43200 here, its real bounds are `startsAt` to `resetsAt`. */
  windowMinutes: number | null;
  /** Model- or bucket-scoped windows carry their scope (e.g. a per-model
   * weekly, a plan quota); account-wide windows leave it undefined. */
  scope?: string;
  /** The provider's own name for the limit this window measures — codex's
   * `codex/primary` — the same in every report of the account, whole or
   * partial; non-empty, without NUL, never two windows of one report alike.
   * The window's identity: a partial report's reading replaces the held
   * one of its meter whatever its length, and its history goes by it with
   * its length and scope. Without one, a window is told from its like (same
   * length and scope) only by its position in the report — so a plugin
   * whose account can hold two limits of one length and scope names every
   * window's meter. A window whose meter the host cannot use (empty, with
   * NUL, or named twice in a report) is not taken, and its report no longer
   * states the whole set of windows. Never shown. */
  meter?: string;
  /** When this window was read, if earlier than its account's report: a
   * window a `partial` report did not name keeps its last reading, and that
   * reading's time. The host fills it. */
  readAt?: number;
  /** The latest moment its provider can have read this window: when the
   * answer that carried it arrived, for a reading the host asked for; the
   * reading's own time, for one a session reported — even one the host
   * admits by its receipt. What tells a window that
   * turned over from one corrected just before its reset. The host fills it,
   * over anything a plugin sets; a window cached before it was kept has
   * none, and its timing is not known. */
  readBy?: number;
  /** Where the window's use went, when its provider says: each part's share
   * of the window's limit, on `usedPct`'s scale, in the provider's order
   * (kimi's month: its chat, its Code). Descriptive only — no limit, reset,
   * forecast or history of its own; the parts need not sum to `usedPct`
   * nor stay below it. */
  parts?: UsagePart[];
}

/** One part of a window's use ([`UsageWindow.parts`]). */
export interface UsagePart {
  /** The provider's own name for the part, shown as it is — like `scope`,
   * nothing on the host tells parts apart by it. */
  name: string;
  /** 0–100, the part's share of the window's limit. */
  usedPct: number;
}

/** Money an account can spend beyond its plan's limits, as its provider
 * states it (kimi's booster wallet). No window: no reset, no forecast.
 * Amounts in MAJOR units of `currency` — 12.5 is $12.50 — the plugin
 * converts its provider's fixed point once. */
export interface ExtraUsage {
  /** ISO 4217 code, as the provider sends it. */
  currency: string;
  /** Spent beyond the plan this month. */
  usedThisMonth: number;
  /** The month's spending cap, above zero; null — none set ("Unlimited"). */
  monthlyCap: number | null;
  /** What is left of a prepaid top-up, when the provider keeps one. */
  balance?: number;
  /** When it was read, if earlier than its account's report — as a
   * window's [`UsageWindow.readAt`]. The host fills it. */
  readAt?: number;
}

/** The period lengths the host names — 5h, day, week, month — in minutes:
 * one place for the host's labels and every plugin's windows. */
export const PERIOD_MINUTES = {
  fiveHours: 300,
  day: 1_440,
  week: 10_080,
  month: 43_200,
} as const;

/**
 * Where a window lies — the contract's definition of it: from the start the
 * plugin stated, else its length back from the reset. None without a reset,
 * without a start or a length, or when the start is not before the reset — a
 * window of no time has nowhere to be drawn.
 *
 * @deprecated The host places the windows itself and calls it no more. It
 * stays for plugins built against it.
 */
export function windowBounds(
  window: Pick<UsageWindow, "resetsAt" | "startsAt" | "windowMinutes">,
): { from: number; to: number } | null {
  const to = window.resetsAt;
  if (to === null) return null;
  const from =
    window.startsAt !== undefined
      ? window.startsAt
      : window.windowMinutes !== null
        ? to - window.windowMinutes * 60_000
        : null;
  return from !== null && from < to ? { from, to } : null;
}

/**
 * The same instant one calendar month earlier, in UTC — where a monthly
 * period that resets at `at` began, for a provider that counts its months
 * on the UTC calendar: a reset on Mar 1 began on Feb 1, 28 or 29 days
 * before, one on Jan 1 on Dec 1, 31 days before. A day the earlier month
 * lacks becomes its last (a reset on Mar 31 began on Feb 28). UTC, never the
 * machine's zone: a reader's daylight-saving shift moves no provider's month.
 */
export function utcMonthBefore(at: number): number {
  const date = new Date(at);
  const year = date.getUTCFullYear();
  // Date.UTC carries a month of -1 into December of the year before.
  const month = date.getUTCMonth() - 1;
  // Day 0 of the month after is the last day of this one.
  const lastDay = new Date(Date.UTC(year, month + 1, 0)).getUTCDate();
  return Date.UTC(
    year,
    month,
    Math.min(date.getUTCDate(), lastDay),
    date.getUTCHours(),
    date.getUTCMinutes(),
    date.getUTCSeconds(),
    date.getUTCMilliseconds(),
  );
}

/** The account-level state of one provider — a claim, or the reasoned
 * absence of one. A union so a chip can't render limits and "unavailable"
 * at once. */
export type AccountUsage =
  | {
      kind: "reported";
      windows: UsageWindow[];
      reportedAt: number;
      /** The pane whose report won freshest-wins — diagnostics only; the
       * host fills it. */
      sourcePaneId: string;
      /** The source saw only some of the account's limits — the windows it
       * names. Each window it does not name keeps its last reading until a
       * report that is not partial says otherwise: a session's live events
       * may carry its rolling windows and never a monthly allowance that
       * only an account read has. */
      partial?: true;
      /** Money the account can spend beyond its plan's limits, when its
       * provider has it. Absent: none. A partial report that does not name
       * it leaves the last reading standing, as it does a window. */
      extraUsage?: ExtraUsage;
    }
  | {
      kind: "unavailable";
      /** Why there are no windows: API-key billing has no plan windows. */
      reason: "api-key";
      reportedAt: number;
    };

/** Token counts by class; every field optional — a row carries the classes
 * it has. In the usage history the classes are the canonical ones a
 * [`CallTokens`] defines. */
export interface TokenCounts {
  input?: number;
  output?: number;
  cacheRead?: number;
  cacheWrite?: number;
  /** Cache writes held for an hour (Anthropic), billed at their own rate. */
  cacheWrite1h?: number;
  reasoning?: number;
  total?: number;
}

/** One pane's live state, as its agent last reported it: how full its
 * context is. The context bag speaks whichever terms the CLI does — a
 * ready-made percentage, or tokens against a window size that may arrive in
 * a SEPARATE report; the host merges bags field-wise.
 *
 * What the pane SPENT is not here: spend is the calls it made, reported one
 * by one as [`UsageCall`]s. */
export interface PaneUsage {
  agent: string;
  /** The session the state belongs to, when the report says. A report that
   * reaches the host before its session's binding is kept by it: the host
   * starts the pane over only for a different session. */
  sessionId?: string;
  /** Monotonic within one reporter session generation; lets the host reject an
   * older async/file delivery after a newer snapshot. */
  sequence?: number;
  context?: {
    usedPct?: number;
    usedTokens?: number;
    windowTokens?: number;
  };
  reportedAt: number;
}

/**
 * One provider API call's tokens, in the classes every agent's usage is
 * mapped into before KeepDeck books it. Mapping a CLI's own convention into
 * these is its plugin's job — and the one place it is done:
 *
 * - `input` is FRESH input: neither read from nor written to a cache. A CLI
 *   that counts its input with the cached prefix in it (OpenAI's convention)
 *   subtracts the cached part here.
 * - `output` is everything billed as output. A CLI that counts reasoning
 *   beside its output adds it here; `reasoning` is then its share of
 *   `output`, shown on its own and never priced a second time.
 * - `cacheWrite` is a write held for five minutes, `cacheWrite1h` one held
 *   for an hour; a CLI that does not tell them apart reports all of it as
 *   `cacheWrite`.
 *
 * A class the CLI does not report is 0.
 */
export interface CallTokens {
  input: number;
  cacheRead: number;
  cacheWrite: number;
  cacheWrite1h?: number;
  output: number;
  reasoning?: number;
}

/**
 * One provider API call, as the usage history books it: once, whoever
 * reports it and however often, priced from the model maker's list price at
 * the time it was made.
 *
 * A call names no session: it belongs to the session of the report that
 * carries it — the one a tail was armed for, or the one a bridge report
 * names in its [`PaneUsage.sessionId`] — and a subagent's call to the
 * conversation it serves.
 */
export interface UsageCall {
  /**
   * Unique within the agent, and the SAME every time the call is reported —
   * the agent's own call id (claude's `message.id`, codex's `response_id`,
   * opencode's step id) or, for an agent with none, the record's place in
   * its store ([`carriedRecord`]'s `ref`). A call reported again with larger
   * counts (a store restating a message as it streams) books only what grew.
   */
  id: string;
  /** When the call was made, unix ms — the record's OWN time, never when it
   * was read: a fork copies calls with their original times, and that is
   * what keeps a copy from counting again. */
  at: number;
  /** Who served it, as the agent says: the maker ("anthropic") or a reseller
   * ("zai-coding-plan"); the host resolves a reseller to the maker. */
  provider: string;
  /** The bare model id the API knows ("claude-opus-5-5") — not a display
   * name, and without a reasoning effort or any other suffix. */
  model: string;
  /** The service-tier mode the call ran in, by the catalogue's name ("fast");
   * absent for the standard tier. */
  mode?: string;
  tokens: CallTokens;
  /**
   * Set when this is no single call but the agent's own running total of
   * what the session spent on `model` since `began` (unix ms, when the count
   * ran from zero): its calls, and what no call record shows — claude's
   * compaction, away summaries and titles. `id` is the same for every report
   * of one count. The host books what the total adds over the calls it
   * booked for the session in between, never less than nothing; a count
   * that began before the deck saw the session only sets where it stands.
   *
   * `until` (unix ms) is up to when a call dated after `at` may be in the
   * total: an agent that ends writes its last calls and its total in no
   * order. The host counts such a call as held if the total has room for it.
   * Absent, no call dated after the total is in it.
   *
   * `running` is how long the processes of the count ran by then, in ms,
   * `started` the date of the last record before the total that says one of
   * them started, and `latest` the latest the total can have been written:
   * `until` can be hours before that. A process that is killed leaves no
   * total, and by these three the host tells the calls no total will ever
   * hold. Without `running` it takes them for held.
   */
  tally?: { began: number; until?: number; latest?: number; running?: number; started?: number };
}

/** What one bridge report normalizes into. `account: null` means the report
 * made no account-level claim (too early to tell — distinct from
 * "unavailable", which is a positive claim of absence). */
export interface NormalizedUsage {
  account: AccountUsage | null;
  pane: PaneUsage | null;
  /** The provider calls the report carries — the usage history's only
   * input. */
  calls?: readonly UsageCall[];
  /** Ids of other stores of the SAME session the record names (codex's
   * subagent threads): the host asks the agent's [`UsageTail.locate`] where
   * each is, and follows it with the pane's own. */
  links?: readonly string[];
  /** Present when the account claim may only count after the pane talked to
   * the API — for a reporter that re-sends the SAME frozen limits on a timer
   * and has no capture time of its own. `null` declares the gate with no
   * usable witness this time: the claim is held, never let through. Absent:
   * the claim stands on its own timestamp (polls, tailed events). */
  accountActivity?: ApiActivity | null;
}

/** A pane's cumulative API counters — they move on every API call and on
 * nothing else, which is what makes them a witness that the limits beside
 * them were refreshed. */
export interface ApiActivity {
  sessionId: string;
  costUsd: number;
  apiDurationMs: number;
}

/** A per-agent normalizer: raw bridge payload → normalized usage, or null
 * when the payload is not recognizable. Pure; time is injected.
 *
 * Six payload keys are HOST-owned transport metadata, not agent schema —
 * a plugin's own payload must not use them: `agent` (the dispatch key),
 * `session` (on a tail's report, the session the tail follows; its calls
 * are booked under it), `catchUp` (the event is a replay of an existing
 * session file at arm time), `sourceAt` (the event's ISO time or unix
 * milliseconds), `sourceMtimeMs` (the file-mtime fallback when the primary
 * timestamp is malformed or clock-skewed), and `sourceRef` (the record's
 * place in its store, read through [`carriedRecord`]). Normalizers may
 * ignore them. */
export type UsageNormalizer = (
  payload: unknown,
  at: number,
) => NormalizedUsage | null;

/** An account-limits document reader for a polled source: response body →
 * account state, or null when unreadable. */
export type LimitsNormalizer = (body: string, at: number) => AccountUsage | null;

/**
 * How the host's native tailer reads this agent's session store for the
 * numbers.
 *
 * This used to be the NAME of a dialect — "claude", "codex", "kimi-wire" —
 * and the reader held an arm per name: which lines carry counts, which
 * fields to trim them down to, how to add them up. Three agents' formats,
 * written into the side that was supposed to know none of them, where every
 * new file-fed CLI meant another arm and every CLI that changed its store
 * meant a change to the host.
 *
 * What replaces it is the same descriptor the status lane already uses. The
 * plugin says which records carry counts and what to keep of them; the
 * reader compares keys and copies fields. Nothing here names an agent.
 */
export interface UsageTail {
  /** Which records carry this agent's numbers: its calls (lane `calls`)
   * and the live state of its pane (lane `usage`). */
  readonly watches: readonly TailWatch[];

  /**
   * A directory of files that contribute to the SAME session as the store
   * being followed, or null when this agent keeps its session in one file.
   *
   * Claude writes a subagent's turns to `<transcript>/subagents/**.jsonl`
   * and kimi a subagent's wire to `<session>/agents/<id>/wire.jsonl`; those
   * calls are the session's spend as much as the root file's — but the rule
   * that turns one path into the other is the agent's. The host used to
   * hold it, which meant every pane of every agent paid a directory read per
   * poll for a convention only one of them has.
   *
   * Given the store's path, answer with a directory. The host lists it, and
   * the directories under it, each poll rather than once, because the files
   * appear as subagents start — long after the tail was armed.
   */
  siblings?(store: string): string | null;

  /**
   * Where the store of a session id named by a `links` watch lives, or null
   * when it cannot be found (yet).
   *
   * codex runs each subagent in a thread of its own, written to a rollout of
   * its own in the shared day-partitioned tree — no directory holds one
   * session's files. The parent's rollout NAMES the child when it spawns it,
   * so a watch carries that record, the normalizer answers its `links`, and
   * this finds the file — the same search the agent's tail already makes for
   * the pane's own session.
   */
  locate?(id: string): Promise<string | null>;

  /**
   * Stores worth reading cold at startup, newest first, when this agent's
   * store records the ACCOUNT's state.
   *
   * The boot catch-up: an agent that also runs outside KeepDeck can have
   * spent quota the deck never saw, so its own files can know fresher limits
   * than a persisted snapshot. The host reads these one at a time until a
   * normalizer makes an account claim, then stops — so answer with a bounded
   * list, and put the likeliest first.
   *
   * Omit unless the store really carries account state; a per-pane token
   * count is worth nothing before any pane exists.
   */
  sweep?(): Promise<readonly string[]>;
}

/** One row out of a session's own file, as the declaration asked for it. */
export interface StoreRow {
  /** Which of the watches it is carried by. */
  readonly watch: number;
  /** The fields that watch named, under the names it named them. */
  readonly record: Record<string, unknown>;
}

/** What a process of the session counted when it left. */
export interface SessionTotal {
  /** When the count began, unix ms. */
  began: number;
  /** One for each model: the calls [`AgentUsage.normalize`] makes of this
   * row, without `until`. */
  counts: UsageCall[];
  /** The date of the last dated row before it, of any kind; null when that
   * is missing or cannot be read. */
  behind: number | null;
  /** The same of the next one behind it in the file, not in time. */
  next: number | null;
  /** How long the processes of the count ran by then, in ms. */
  running: number | null;
}

/** A row that says the session was started, or something like it: what counts
 * as a start is the host's to say. */
export interface SessionStart {
  at: number | null;
  /** How, in the agent's own word; empty where it says none. */
  name: string;
}

export type SessionRow = ({ kind: "total" } & SessionTotal) | ({ kind: "start" } & SessionStart);

/** Where an agent's sessions have their files. */
export interface SessionFiles {
  /** By a session's id, those that can be its own, the likeliest first. */
  readonly bySession: ReadonlyMap<string, readonly string[]>;
  /** Every folder they can be in was listed: a session that is not here has
   * none any more. */
  readonly complete: boolean;
}

/**
 * For an agent that reports running totals ([`UsageCall.tally`]): how all of
 * them, and each start of a process, are read out of a session's own file.
 *
 * The host asks for it where its books hold more than the totals explain:
 * only the file tells a call counted twice from one a killed process made.
 */
export interface UsageProof {
  /** Which rows are needed. Every one is handed over, and one row to one
   * watch: the first that matches. */
  readonly watches: readonly TailWatch[];
  /** The files of every session there is. */
  files(): Promise<SessionFiles>;
  /** What the rows of one file say, in its order. */
  read(rows: readonly StoreRow[]): SessionRow[];
}

/** The usage half of an agent contribution.
 *
 * BUILT-IN (in-process) agents only for now: the external tier does not
 * carry usage across its RPC boundary — the store invokes `normalize`
 * synchronously per report, and a cross-realm proxy is necessarily async.
 * An external plugin's declaration is ignored with a host-log warning. */
export interface AgentUsage {
  /** Normalize this agent's bridge usage payloads (statusLine reports,
   * tailed session-file events — whatever its reporters emit). */
  normalize: UsageNormalizer;
  /** Follow the session file named by this agent's bindings (the binding's
   * transcriptPath is the file), carrying the records this declares. */
  tail?: UsageTail;
  /** Reads a session's running totals whole, for one that reports any. */
  proof?: UsageProof;
  /** Account limits: the host calls `read` on a slow interval while one of
   * this agent's panes is live (and once at boot), and hands what came back
   * to `normalize`. `read` is the plugin's own fetch, through its services —
   * typically `rpc` or `http`. */
  limits?: AgentLimits;
}

/** One limits read: the opaque body `normalize` parses, and when the source
 * could first have seen it (unix ms) — the host dates the claim by it. */
export interface LimitsRead {
  body: string;
  sourceAt?: number;
}

export interface AgentLimits {
  read(): Promise<LimitsRead>;
  normalize: LimitsNormalizer;
}

/* ---- Authoring helpers ----------------------------------------------- *
 * The tolerant-reading idiom every normalizer shares: never throw, drop
 * what doesn't parse, keep the rest. */

/**
 * Everything one agent asked to have carried out of its store, in the order
 * the reader must try it.
 *
 * An agent declares its watches in TWO places, because they answer to two
 * different halves of its contribution: the records that carry its numbers
 * belong to the usage contract, the ones that carry its turn edges to the
 * status contract. Merging them is a THIRD decision, and it lives here
 * rather than at the call site because order is load-bearing twice over and
 * a rule that lives in a comment beside one caller is a rule the next caller
 * will not know about:
 *
 * - the FIRST watch to match a record carries it, so whichever list goes
 *   first can silently take a record the other one was written for;
 * - the usage watches' own order is the CATCH-UP order — what qualifies the
 *   numbers has to land before the numbers.
 *
 * Usage first, therefore, and the numbers keep their declared order. A
 * record may feed both lanes: first-match precedence is scoped to each
 * lane, so a status metadata watch cannot steal the usage model record.
 */
export function tailWatches(
  usage: UsageTail | undefined,
  status: { readonly watches: readonly TailWatch[] } | undefined,
): readonly TailWatch[] {
  return [...(usage?.watches ?? []), ...(status?.watches ?? [])];
}

/**
 * The fields a usage watch carried, out of one tailer report — or null when
 * this report is not a carried record at all.
 *
 * A normalizer's first move, and the reason it is here rather than repeated
 * in each plugin: the envelope around a carried record is the HOST's
 * transport, so a plugin that reached into it by hand would be reading a
 * shape it does not own, in as many copies as there are agents.
 *
 * What comes back is flat, and its keys are the ones the watch named — a
 * dotted `keep` arrives as a dotted KEY, not as rebuilt nesting, so
 * `message.usage.output_tokens` is read under exactly that name.
 */
export function carriedUsageRecord(
  payload: unknown,
): Record<string, unknown> | null {
  return carriedRecord(payload)?.record ?? null;
}

/** Where a carried record sits in its store: the file, and the byte offset
 * of its line. Stable for as long as the file is, which makes it the call id
 * of an agent whose store has none. */
export interface RecordRef {
  file: string;
  offset: number;
}

/** A carried record with what the host knows about it besides its fields. */
export interface CarriedRecord {
  /** The fields its watch named, under the names it named them. */
  record: Record<string, unknown>;
  /** The lane the watch that carried it declared: one record may ride two
   * (kimi's `usage.record` is a gauge reading AND a call), and the reading
   * it is due differs by lane. */
  lane: TailLane | null;
  /** The fields of the latest `context` watch record before it in the same
   * file (the model codex's calls run on, kimi's real model id) — null when
   * the file has shown none yet. */
  context: Record<string, unknown> | null;
  /** The fields of the first `context` watch record AFTER it in the same
   * file, for a `calls` record that states no time of its own: it was written
   * by then. Null when there was none yet as the file was read. */
  next: Record<string, unknown> | null;
  /** The record's own time, unix ms; for one that states none, the file's. */
  at: number | undefined;
  /** Where it sits in its store. */
  ref: RecordRef | null;
}

/** A carried record out of one tailer report, or null when this report is
 * not one — the transport around it is the HOST's, read here once. */
export function carriedRecord(payload: unknown): CarriedRecord | null {
  if (!isJsonRecord(payload)) return null;
  const event = payload.event;
  if (!isJsonRecord(event) || event.type !== CARRIED_RECORD) return null;
  if (!isJsonRecord(event.record)) return null;
  const ref = payload.sourceRef;
  const file = isJsonRecord(ref) ? asNonEmptyString(ref.file) : undefined;
  const offset = isJsonRecord(ref) ? asFiniteNumber(ref.offset) : undefined;
  const lane = event.lane;
  return {
    record: event.record,
    lane: lane === "status" || lane === "usage" || lane === "calls" ? lane : null,
    context: isJsonRecord(event.context) ? event.context : null,
    next: isJsonRecord(event.next) ? event.next : null,
    at: instantOf(payload.sourceAt),
    ref: file !== undefined && offset !== undefined ? { file, offset } : null,
  };
}

/** An instant as stores write one — an ISO string or unix milliseconds — in
 * unix ms. */
function instantOf(value: unknown): number | undefined {
  if (typeof value === "number") return Number.isFinite(value) ? value : undefined;
  if (typeof value !== "string" || value === "") return undefined;
  const parsed = Date.parse(value);
  return Number.isFinite(parsed) ? parsed : undefined;
}


/** A finite number or undefined — never NaN/Infinity into the store. */
export function asFiniteNumber(value: unknown): number | undefined {
  return typeof value === "number" && Number.isFinite(value) ? value : undefined;
}

/** A non-empty string or undefined. */
export function asNonEmptyString(value: unknown): string | undefined {
  return typeof value === "string" && value !== "" ? value : undefined;
}

/** Clamp a percentage into 0–100. */
export function clampPercent(value: number): number {
  return Math.min(100, Math.max(0, value));
}

/** A count as quota documents actually spell one — a number, or a numeric
 * STRING. Two providers send strings ("used":"7", "limit":"16000"): kimi's
 * usages endpoint and codex's `individualLimit`. `asFiniteNumber` rejects
 * those, which is exactly how codex's plan quota went unread. */
export function asCount(value: unknown): number | undefined {
  if (typeof value === "number" && Number.isFinite(value)) return value;
  if (typeof value === "string" && value !== "") {
    const parsed = Number(value);
    return Number.isFinite(parsed) ? parsed : undefined;
  }
  return undefined;
}

/** A percent a plugin computed, in hundredths: division leaves float
 * residue (7/100*100 = 7.000000000000001, 0.07*100 likewise) that would
 * otherwise reach the store and the journal verbatim, while a real 0.4% of
 * a large allowance must survive. */
export function toHundredths(pct: number): number {
  return Math.round(pct * 100) / 100;
}

/**
 * A rolling window that arrives as a PERCENTAGE — 0–100 consumed, the reset
 * as unix SECONDS — as one normalized window. The rolling-window sibling of
 * [`allowanceWindow`]: claude's statusLine, codex's rollout and its
 * app-server all report this shape under their own field names, so the
 * caller reads its fields and this owns the conversion. `null` without a
 * usable percentage.
 */
export function percentWindow(fields: {
  usedPct: unknown;
  resetsAtSeconds: unknown;
  windowMinutes: number | null;
  scope?: string;
}): UsageWindow | null {
  const usedPct = asFiniteNumber(fields.usedPct);
  if (usedPct === undefined) return null;
  const resetsAt = asFiniteNumber(fields.resetsAtSeconds);
  return {
    usedPct: clampPercent(usedPct),
    resetsAt: resetsAt !== undefined ? resetsAt * 1000 : null,
    windowMinutes: fields.windowMinutes,
    ...(fields.scope ? { scope: fields.scope } : {}),
  };
}

/** The account claim a normalizer makes: these windows, as of `at`. The
 * reporting pane is the host's to fill. */
export function reportedLimits(
  windows: UsageWindow[],
  at: number,
  opts: { partial?: boolean; extraUsage?: ExtraUsage } = {},
): AccountUsage {
  return {
    kind: "reported",
    windows,
    reportedAt: at,
    sourcePaneId: "",
    ...(opts.partial ? { partial: true } : {}),
    ...(opts.extraUsage ? { extraUsage: opts.extraUsage } : {}),
  };
}

/** A response body as a JSON object, or null when it is not JSON or not an
 * object — the first step of every polled limits document. */
export function parseJsonRecord(text: string): Record<string, unknown> | null {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    return null;
  }
  return isJsonRecord(value) ? value : null;
}

/**
 * An absolute allowance — `{limit, used?, remaining?}` counts — as one
 * normalized window. The shape plans that meter credits share (kimi's
 * quota document, codex's business/Enterprise `individualLimit`), distinct
 * from the rolling-window shape that already arrives as a percentage.
 * `null` without a positive limit or any consumed/remaining count — a
 * percentage cannot be made from less. The reset instant, the period and
 * where it began stay the caller's: providers disagree on where and in what
 * unit they live.
 */
export function allowanceWindow(
  value: unknown,
  opts: {
    resetsAt?: number | null;
    windowMinutes: number | null;
    startsAt?: number;
    scope?: string;
  },
): UsageWindow | null {
  if (!isJsonRecord(value)) return null;
  const limit = asCount(value.limit);
  if (limit === undefined || limit <= 0) return null;
  const used = asCount(value.used);
  const remaining = asCount(value.remaining);
  const usedPct =
    used !== undefined
      ? (used / limit) * 100
      : remaining !== undefined
        ? ((limit - remaining) / limit) * 100
        : undefined;
  if (usedPct === undefined) return null;
  return {
    usedPct: toHundredths(clampPercent(usedPct)),
    resetsAt: opts.resetsAt ?? null,
    windowMinutes: opts.windowMinutes,
    ...(opts.startsAt !== undefined ? { startsAt: opts.startsAt } : {}),
    ...(opts.scope ? { scope: opts.scope } : {}),
  };
}

/** Every token count field, once — the compiler holds it to TokenCounts. */
const TOKEN_COUNT_KEYS = keyList<Required<TokenCounts>>()(["input", "output", "cacheRead", "cacheWrite", "cacheWrite1h", "reasoning", "total"]);

/** Collect present token fields; undefined when none are — an empty counts
 * object would read as "reported zero of everything". */
export function collectTokenCounts(
  fields: Record<keyof TokenCounts, unknown>,
): TokenCounts | undefined {
  const counts: TokenCounts = {};
  for (const key of TOKEN_COUNT_KEYS) {
    const value = asFiniteNumber(fields[key]);
    if (value !== undefined) counts[key] = value;
  }
  return Object.keys(counts).length > 0 ? counts : undefined;
}
