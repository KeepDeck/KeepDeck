import type { TokenCounts } from "../../ipc/generated/usage/TokenCounts";
import type { UsageRepairDecided } from "../../ipc/generated/usage/UsageRepairDecided";
import type { UsageRepairDecision } from "../../ipc/generated/usage/UsageRepairDecision";
import type { UsageRepairOffer } from "../../ipc/generated/usage/UsageRepairOffer";
import type { UsageRepairOutcome } from "../../ipc/generated/usage/UsageRepairOutcome";
import type { UsageRepairPick } from "../../ipc/generated/usage/UsageRepairPick";
import type { UsageRepairRow } from "../../ipc/generated/usage/UsageRepairRow";
import type { UsageRepairs } from "../../ipc/generated/usage/UsageRepairs";
import { formatLocalDay, formatStep } from "../format";
import { formatTokens, modelLabel } from "../usage/format";
import { notDoneWords, notNowWords, repairWhyWords } from "./repairWords";
import { partCost } from "./statsCost";
import { shortSession } from "./statsNames";

/**
 * What an older KeepDeck counted twice, as Statistics says it: the line that
 * leads there, the lines to decide on, and what was decided. What counts as
 * twice, and what may be changed, is the core's.
 */

/** What the reader decided last, and what became of it; no outcome where the
 * core could not be asked. */
export interface RepairAttempt {
  did: "apply" | "keep" | "undo";
  outcome: UsageRepairOutcome | null;
}

export const REPAIR = {
  title: "Usage counted twice",
  intro:
    "Earlier versions of KeepDeck could count calls twice when a session was resumed. These are the ones the session's own file proves. A backup of your usage history is made before anything is changed, and every change can be undone.",
  review: "Review",
  apply: "Apply",
  keep: "Keep the figures as they are",
  close: "Close",
  undo: "Undo",
  applyLater: "Apply",
  checking: "KeepDeck is still looking through your sessions. More can show up here.",
  nothing: "Nothing is counted twice, as far as the sessions' files show.",
  decided: "Decided",
  unchecked: "Could not be checked",
  cacheReads: "Overview shows cache reads beside its Tokens, so that figure falls by less.",
  columns: ["", "Now", "After", "Difference"],
} as const;

const several = (count: number, one: string, many: string) => `${count.toLocaleString("en-US")} ${count === 1 ? one : many}`;

/** What tokens are told in. Reasoning is a share of the output. */
const CLASSES: readonly { label: string; of(tokens: TokenCounts): number }[] = [
  { label: "Input", of: ({ input }) => input ?? 0 },
  { label: "Output", of: ({ output }) => output ?? 0 },
  { label: "Cache reads", of: ({ cacheRead }) => cacheRead ?? 0 },
  { label: "Cache writes", of: ({ cacheWrite, cacheWrite1h }) => (cacheWrite ?? 0) + (cacheWrite1h ?? 0) },
];

function sessionsOf(rows: readonly UsageRepairRow[]): number {
  return new Set(rows.map(({ session }) => JSON.stringify([session.agent, session.id]))).size;
}

const holdCacheReads = (rows: readonly UsageRepairRow[]) => rows.some(({ tokens }) => (tokens.cacheRead ?? 0) > 0);

/** "1.2M tokens with cache reads": Overview's own Tokens leave those out. */
function tokensOf(rows: readonly UsageRepairRow[]): string {
  const tokens = rows.reduce((sum, row) => CLASSES.reduce((all, { of }) => all + of(row.tokens), sum), 0);
  return `${formatTokens(tokens)} tokens${holdCacheReads(rows) ? " with cache reads" : ""}`;
}

/** "1.2M tokens with cache reads, ≈$3.40" */
function amountOf(rows: readonly UsageRepairRow[]): string {
  const priced = rows.filter((row) => row.costUsd !== null);
  const costUsd = priced.length === 0 ? null : priced.reduce((sum, row) => sum + (row.costUsd ?? 0), 0);
  const said = tokensOf(rows);
  return costUsd === null ? said : `${said}, ${partCost({ costUsd, unpriced: priced.length < rows.length ? 1 : 0 })}`;
}

/** The line on the Overview; none while there is nothing to decide. */
export function repairNotice(repairs: UsageRepairs | null): string | null {
  if (repairs === null || repairs.offered.length === 0) return null;
  const sessions = sessionsOf(repairs.offered);
  return `${several(sessions, "session was", "sessions were")} counted too high by ${tokensOf(repairs.offered)}.`;
}

/** The way to what was decided, with how many that are, and to what could not
 * be checked, under the statistics; none without either. */
export function repairLink(repairs: UsageRepairs | null): string | null {
  const { decided = [], unchecked = [] } = repairs ?? {};
  if (decided.length > 0) return `${REPAIR.title} (${decided.length})`;
  return unchecked.length > 0 ? REPAIR.title : null;
}

/** A line, told apart by its figures too: one that changed is another. */
function rowKey({ session, model, quarter, tokens }: UsageRepairRow): string {
  return JSON.stringify([session.agent, session.id, model, quarter, CLASSES.map(({ of }) => of(tokens))]);
}

function offerOf({ session, model, quarter, tokens }: UsageRepairRow): UsageRepairOffer {
  return { session, model, quarter, tokens };
}

interface LineView {
  /** Its session, and the workspace if that is known. */
  name: string;
  /** The whole id of the session. */
  title: string;
  /** Its quarter hour and model. */
  about: string;
}

export interface OfferedView extends LineView {
  key: string;
  ticked: boolean;
  classes: { label: string; now: string; after: string; less: string }[];
  /** What it costs less. */
  cost: string | null;
  why: string;
}

export interface DecidedView extends LineView {
  id: number;
  amount: string;
  /** What was decided, and what can be done about it now. */
  state: string;
  action: { label: string; undoes: boolean };
}

export interface RepairView {
  note: string | null;
  /** What became of the last decision. */
  outcome: { text: string; failed: boolean; left: string[] } | null;
  offered: OfferedView[];
  /** All that has a tick, together; none without one. */
  total: string | null;
  /** What to know of the total beside Overview's figures. */
  totalNote: string | null;
  decided: DecidedView[];
  unchecked: string[];
}

function lineView(row: UsageRepairRow): LineView {
  const until = row.start + 15 * 60_000;
  const time = (at: number) => formatStep(at, "hour");
  return {
    name: [shortSession(row.session.id), row.place?.workspaceName].filter(Boolean).join(" · "),
    title: row.session.id,
    about: `${formatLocalDay(row.start, true)}, ${time(row.start)}–${time(until)} · ${modelLabel(row.model, row.modelName)}`,
  };
}

function offeredView(row: UsageRepairRow, ticked: boolean): OfferedView {
  const booked = row.booked ?? row.tokens;
  const { calls } = row.run;
  return {
    ...lineView(row),
    key: rowKey(row),
    ticked,
    classes: CLASSES.filter(({ of }) => of(booked) > 0).map(({ label, of }) => {
      const less = of(row.tokens);
      return { label, now: formatTokens(of(booked)), after: formatTokens(of(booked) - less), less: less > 0 ? `−${formatTokens(less)}` : "0" };
    }),
    cost: row.costUsd === null ? null : `${partCost({ costUsd: row.costUsd, unpriced: 0 })} less`,
    why: calls === 1 ? "This call was counted twice." : `These ${calls.toLocaleString("en-US")} calls were counted twice.`,
  };
}

const DECISIONS: Record<UsageRepairDecision, { state: string; action: DecidedView["action"] }> = {
  applied: { state: "Taken out", action: { label: REPAIR.undo, undoes: true } },
  kept: { state: "Kept as it was", action: { label: REPAIR.applyLater, undoes: false } },
  undone: { state: "Put back", action: { label: REPAIR.applyLater, undoes: false } },
};

function decidedView({ id, decision, row }: UsageRepairDecided): DecidedView {
  return { ...lineView(row), id, amount: amountOf([row]), ...DECISIONS[decision] };
}

const DONE: Record<RepairAttempt["did"], string> = {
  apply: "taken out of your statistics",
  keep: "kept as they were",
  undo: "put back",
};

function outcomeView({ did, outcome }: RepairAttempt, backups: boolean): RepairView["outcome"] {
  if (outcome === null) return { text: "KeepDeck does not know whether this was carried out. The log says why.", failed: true, left: [] };
  if (outcome.kind === "notNow") return { text: notNowWords(outcome.why, backups), failed: true, left: [] };
  const { done, notDone, copy } = outcome;
  const told = done.length === 0 ? "Nothing was changed." : `${several(done.length, "entry", "entries")} ${done.length === 1 && did === "keep" ? "kept as it was" : DONE[did]}.`;
  return {
    text: copy === null ? told : `${told} The backup from before is ${copy}.`,
    failed: done.length === 0,
    left: notDone.map(({ pick, why }) => (pick.kind === "offered" ? `${shortSession(pick.session.id)}: ${notDoneWords(why)}` : notDoneWords(why))),
  };
}

/** The sessions that cannot be checked, by the reason. */
function uncheckedView(unchecked: UsageRepairs["unchecked"]): string[] {
  const sessions = new Map<string, Set<string>>();
  for (const { session, why } of unchecked) {
    for (const words of why.map(repairWhyWords)) sessions.set(words, (sessions.get(words) ?? new Set()).add(session.id));
  }
  return [...sessions].map(([words, ids]) => `${several(ids.size, "session", "sessions")}: ${words}.`);
}

/** `unticked`: the keys of the lines whose tick the reader took away.
 * `backups`: whether copies of the history are listed beside it. */
export function repairView(repairs: UsageRepairs | null, last: RepairAttempt | null, unticked: ReadonlySet<string>, backups: boolean): RepairView {
  const { checking = true, offered = [], decided = [], unchecked = [] } = repairs ?? {};
  const ticked = offered.filter((row) => !unticked.has(rowKey(row)));
  return {
    note: checking ? REPAIR.checking : offered.length === 0 && decided.length === 0 ? REPAIR.nothing : null,
    outcome: last && outcomeView(last, backups),
    offered: offered.map((row) => offeredView(row, !unticked.has(rowKey(row)))),
    total: ticked.length === 0 ? null : `Together ${amountOf(ticked)}`,
    totalNote: holdCacheReads(ticked) ? REPAIR.cacheReads : null,
    decided: decided.map(decidedView),
    unchecked: uncheckedView(unchecked),
  };
}

/** The lines with a tick, as the core is told of them. */
export function tickedOffers(repairs: UsageRepairs | null, unticked: ReadonlySet<string>): UsageRepairOffer[] {
  return (repairs?.offered ?? []).filter((row) => !unticked.has(rowKey(row))).map(offerOf);
}

export function picksOf(offers: readonly UsageRepairOffer[]): UsageRepairPick[] {
  return offers.map((offer) => ({ kind: "offered", ...offer }));
}
