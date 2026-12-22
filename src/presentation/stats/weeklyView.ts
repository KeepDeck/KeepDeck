import { formatLocalDay, formatStep } from "../format";
import { formatPct, formatShare, formatTokens, formatUsd } from "../usage/format";
import { amountOf, type StatsMeasure, type UsageTally } from "../../domain/usage/stats/measure";
import type { UsageAchievementLadder } from "../../domain/usage/achievements/ladders";
import { nextAchievements } from "../../domain/usage/achievements/ladders";
import type { UsageRow } from "../../domain/usage/history/event";
import {
  breakdown,
  measureChange,
  rowsIn,
  statsTotals,
  usageTimeline,
  type BreakdownRow,
  type StatsTotals,
  type UsageStep,
} from "../../domain/usage/stats/fold";
import { teamKey, teamProvenance, type TeamHistory } from "../../domain/usage/stats/teams";
import {
  oldestWeekBack,
  weekRhythm,
  weekSpans,
  weeksBack,
  type WeekSpans,
} from "../../domain/usage/stats/weekly";
import { localDayFromOrdinal, localDayNumber, localDayStart, shiftDay } from "../../domain/usage/time";
import type { LimitsPeaks } from "../../ipc/generated/limits/LimitsPeaks";
import { windowKey, windowNames, type WindowName } from "../usage/limitWindows";
import { tallySum } from "./statsCost";
import { changeView, displayAmount, measureNote, nothingToDraw, type ChangeView } from "./statsMeasures";
import { modelNames, teamName, type GroupName } from "./statsNames";

/**
 * The Weekly tab, settled: one calendar week as a report in the reader's
 * measure — its amount against the week before, what it went on in plain sentences, where it
 * sits among the recent weeks, its rhythm, the fullest limit readings seen
 * in it, and (this week) the badges nearest to falling.
 */

/** How many weeks the calendar shows, and how many groups each list names. */
export const CALENDAR_WEEKS = 18;
export const WEEKLY_LIST_TOP = 3;
export const BADGES_SHOWN = 4;
const DAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

export interface WeeklyListRowView extends GroupName {
  key: string;
  share: string;
  amount: string;
  folded: boolean;
}

export interface BarView {
  label: string;
  /** Relative to the tallest bar, 0–1; a bar with any amount keeps a
   * sliver so it never reads as none. */
  height: number;
  title: string;
}

export interface BarsView {
  title: string;
  bars: BarView[];
  /** Whether each bar names itself under it — not 24 hour numbers. */
  labelled: boolean;
  /** Said in place of the bars when they have nothing to draw. */
  empty: string | null;
}

export interface WeeklyView {
  /** The weeks the arrows go to, by their Monday's day ordinal — `week:
   * null` is this week, which follows the calendar; an arrow with nowhere to
   * go is null. */
  nav: {
    label: string;
    older: { week: number } | null;
    newer: { week: number | null } | null;
    olderLabel: string;
    newerLabel: string;
  };
  headline: { label: string; value: string; change: ChangeView | null; caption: string };
  lines: string[];
  calendar: { title: string; caption: string; weeks: { key: number; days: { key: number; level: number; title: string; selected: boolean }[] }[] };
  rhythm: BarsView[];
  peaks: {
    title: string;
    caption: string;
    rows: { key: string; label: string; since: string | null; pct: string }[];
    /** Said in place of the rows. */
    empty: string | null;
    /** Which limits are missing because nothing was known of them yet. */
    later: string | null;
  };
  /** `empty` is said in place of the rows of a week with no usage. */
  lists: { title: string; rows: WeeklyListRowView[]; empty: string | null }[];
  badges: { title: string; link: string; rows: { id: string; title: string; pct: string }[] } | null;
  notes: string[];
}

/** The report itself — what the week came to and what it went on —
 * shared by the tab and the weekly digest, so the two can never tell one
 * week two ways. */
export interface WeekReportView {
  week: WeekSpans;
  /** The week's usage as folded — the digest words it without the dialog's
   * "+" legend. */
  totals: StatsTotals;
  headline: WeeklyView["headline"];
  lines: string[];
}

/** The key a model was booked under: it carries its provider, so two
 * providers of one model stay two groups. */
const modelKey = (row: UsageRow) => row.model ?? "";

/** The report's words that change with the measure. Exhaustive: a new
 * measure names its own or fails to compile. */
const REPORT_WORDS: Record<StatsMeasure, { headline: [thatWeek: string, thisWeek: string]; share: string; day: string }> = {
  spend: { headline: ["Spent that week", "Spent this week"], share: "of the spend", day: "the costliest day" },
  tokens: { headline: ["Tokens that week", "Tokens this week"], share: "of the tokens", day: "the busiest day" },
};

/** The reported week in words: this week while it runs, that week once it
 * is over. */
const weekPhrase = (week: WeekSpans) => (week.complete ? "that week" : "this week");

export function weekReportView(rows: readonly UsageRow[], now: number, back: number, measure: StatsMeasure): WeekReportView {
  const words = REPORT_WORDS[measure];
  const week = weekSpans(now, back);
  const current = rowsIn(rows, week.current);
  const totals = statsTotals(current);
  const change = measureChange(totals, statsTotals(rowsIn(rows, week.prior)), measure);
  const days = usageTimeline(current, week.current, "day", measure);
  const top = days.reduce<UsageStep | null>((best, day) => (best === null || amountOf(day, measure) > amountOf(best, measure) ? day : best), null);
  const models = breakdown(current, [], modelKey, WEEKLY_LIST_TOP, measure);
  const names = modelNames(models);
  const [topModel] = models;
  const lines: string[] = [];
  if (topModel !== undefined && topModel.folded === 0 && topModel.amount > 0) {
    lines.push(
      `${names.get(topModel.key)?.name ?? topModel.key} ran ${formatShare(topModel.share)} ${words.share}; ` +
        `output was ${formatTokens(totals.outputTokens)} tokens, reasoning included.`,
    );
  }
  // What the cache saved is money; said only where money is counted.
  if (measure === "spend" && totals.pricedEvents > 0 && totals.savedUsd > 0) {
    lines.push(
      `Cache reads cost ${formatUsd(totals.savedUsd, { approx: true })} less than the same tokens as input would have, at list price.`,
    );
  }
  if (totals.sessions > 0) {
    const day = top !== null && amountOf(top, measure) > 0
      ? `; ${words.day} was ${formatStep(top.start, "day", "long")} (${displayAmount(top, measure)})`
      : "";
    lines.push(`${totals.sessions} session${totals.sessions === 1 ? "" : "s"} with usage${day}.`);
  }
  return {
    week,
    totals,
    headline: {
      label: words.headline[week.complete ? 0 : 1],
      value: displayAmount(totals, measure),
      change: change === null ? null : changeView(change, measure),
      caption:
        change !== null
          ? week.complete ? "vs the week before" : "vs last week at this point"
          // A fall to nothing keeps its change; nothing against nothing is said.
          : current.length === 0 ? `no usage ${weekPhrase(week)}` : "no comparable week before",
    },
    lines,
  };
}

/** The week to report on: the one opening on `monday`, a day ordinal, or
 * this week for null. */
export function shownWeek(monday: number | null, now: number): WeekSpans {
  const day = monday === null ? null : localDayFromOrdinal(monday);
  return weekSpans(now, day === null ? 0 : weeksBack(day, now));
}

export function weeklyView(
  rows: readonly UsageRow[],
  input: {
    now: number;
    /** The reported week's Monday as a day ordinal, or null for this week. */
    week: number | null;
    teams: TeamHistory;
    /** The limits' highest readings in that week, null until they are
     * read. */
    peaks: LimitsPeaks | null;
    /** The badge ladders as of now — only this week shows how close they are. */
    ladders: readonly UsageAchievementLadder[];
    measure: StatsMeasure;
  },
): WeeklyView {
  const { now, teams, measure } = input;
  const back = weeksBack(shownWeek(input.week, now).monday, now);
  const report = weekReportView(rows, now, back, measure);
  const { week } = report;
  const current = rowsIn(rows, week.current);
  const totals = statsTotals(current);
  const models = breakdown(current, [], modelKey, WEEKLY_LIST_TOP, measure);
  const names = modelNames(models);
  const groupsOfTeams = breakdown(current, [], (row) => teamKey(row, teams), WEEKLY_LIST_TOP, measure);
  const rhythm = weekRhythm(current, week.current);
  // A week with no usage says so in words, never as empty cards.
  const noUsage = current.length === 0 ? `No usage ${weekPhrase(week)}` : null;
  const rhythmEmpty = nothingToDraw(noUsage, totals.pricedEvents > 0, measure);
  const provenance = teamProvenance(current, teams);
  const inferred = [...provenance.values()].some((p) => p !== "recorded");
  return {
    nav: {
      label: back === 0 ? `This week · ${formatLocalDay(week.current.from)} – today` : weekRange(week.current.from, week.current.to),
      older: back < oldestWeekBack(rows, now) ? { week: shiftDay(week.monday, -7) } : null,
      newer: back === 0 ? null : { week: back === 1 ? null : shiftDay(week.monday, 7) },
      olderLabel: "Earlier week",
      newerLabel: "Later week",
    },
    headline: report.headline,
    lines: report.lines,
    calendar: calendarView(rows, now, week.monday, measure),
    rhythm: [
      { title: "By day", bars: bars(rhythm.byWeekday, (i) => DAYS[i] ?? "", measure), labelled: true, empty: rhythmEmpty },
      { title: "By hour, local time", bars: bars(rhythm.byHour, (i) => `${i}:00`, measure), labelled: false, empty: rhythmEmpty },
    ],
    peaks: peaksView(input.peaks, week),
    lists: [
      list("Teams", groupsOfTeams, (group) => teamName(group, teams, provenance.get(group.key)), noUsage, measure),
      list("Models", models, (group) => names.get(group.key) ?? { name: group.key, source: null }, noUsage, measure),
    ],
    badges: back === 0 ? badgesView(input.ladders) : null,
    notes: [
      measureNote(tallySum(totals), measure, { cacheReads: true }),
      ...(inferred ? ["Teams of usage booked before teams were recorded are inferred, and marked so."] : []),
    ],
  };
}

/** Each limit's highest reading in the week, the fullest first. One known
 * only since a day in it says so: it may have been higher before. Limits are
 * told apart, but not by their provider's own names for them: such a name
 * here may be an earlier one than on the Limits tab.
 *
 * While it is not all read, nothing is said of what is missing: it may come
 * to light yet. */
function peaksView(known: LimitsPeaks | null, week: WeekSpans): WeeklyView["peaks"] {
  const peaks = [...(known?.peaks ?? [])].sort((left, right) => right.usedPct - left.usedPct);
  const later = known?.laterKnown ?? [];
  // Rows and line in one call: a name in one may be another's in the other.
  const nameOf = windowNames([...peaks, ...later]);
  const label = (window: WindowName) => `${window.agent} ${nameOf(window, "long")}`;
  const allRead = known !== null && known.laterKnown !== null;
  return {
    title: "Limits — highest readings",
    caption: "as reported in the week",
    rows: peaks.map((peak) => ({
      key: windowKey(peak),
      label: label(peak),
      since: localDayNumber(peak.coveredSince) > week.monday ? `since ${formatLocalDay(peak.coveredSince)}` : null,
      pct: formatPct(peak.usedPct, "used"),
    })),
    empty: allRead && peaks.length === 0 ? noPeaks(known.knownSince, week) : null,
    later:
      allRead && week.complete && later.length > 0 && knownBy(known.knownSince, week)
        ? `Not recorded yet that week: ${later.map((limit) => `${label(limit)} (from ${formatLocalDay(limit.coveredSince)})`).join(", ")}.`
        : null,
  };
}

/** Whether any limit was known by the end of the week. */
const knownBy = (knownSince: number | null, week: WeekSpans) => knownSince !== null && knownSince < week.current.to;

/** Why a week shows no reading: it is running and has none yet, it had none,
 * or it was before any that are known. */
function noPeaks(knownSince: number | null, week: WeekSpans): string {
  if (!week.complete) return "No limit readings yet this week.";
  return knownBy(knownSince, week) ? "No limit readings that week." : "Readings for this week are no longer kept.";
}

/** What a calendar square stands for, by measure. */
const CALENDAR_CAPTIONS: Record<StatsMeasure, string> = {
  spend: "each square is a day's spend",
  tokens: "each square is a day's tokens",
};

function weekRange(from: number, to: number): string {
  return `${formatLocalDay(from)} – ${formatLocalDay(to - 1)}`;
}

function list(
  title: string,
  groups: readonly BreakdownRow[],
  nameOf: (group: BreakdownRow) => GroupName,
  empty: string | null,
  measure: StatsMeasure,
): WeeklyView["lists"][number] {
  return {
    title,
    empty,
    rows: groups.map((group) => ({
      key: group.key,
      ...nameOf(group),
      share: group.folded > 0 ? "" : formatShare(group.share),
      amount: displayAmount(group, measure),
      folded: group.folded > 0,
    })),
  };
}

function bars(bins: readonly UsageTally[], labelOf: (index: number) => string, measure: StatsMeasure): BarView[] {
  const top = Math.max(...bins.map((bin) => amountOf(bin, measure)), 0);
  return bins.map((bin, index) => {
    const amount = amountOf(bin, measure);
    return {
      label: labelOf(index),
      height: top > 0 && amount > 0 ? Math.max(amount / top, 0.02) : 0,
      // The one amount display: in money, "—" for unpriced usage alone, "+" beside it.
      title: `${labelOf(index)}: ${displayAmount(bin, measure)}`,
    };
  });
}

/** The recent weeks, a square per day shaded by its amount — five levels,
 * the darkest the busiest day shown; the selected week outlined. */
function calendarView(rows: readonly UsageRow[], now: number, selected: number, measure: StatsMeasure): WeeklyView["calendar"] {
  const lastMonday = weekSpans(now, 0).monday;
  const firstMonday = shiftDay(lastMonday, -7 * (CALENDAR_WEEKS - 1));
  const steps = usageTimeline(rows, { from: localDayStart(firstMonday), to: now + 1 }, "day", measure);
  const top = Math.max(...steps.map((step) => amountOf(step, measure)), 0);
  const weeks: WeeklyView["calendar"]["weeks"] = [];
  steps.forEach((step, index) => {
    const weekIndex = Math.floor(index / 7);
    const monday = shiftDay(firstMonday, weekIndex * 7);
    weeks[weekIndex] ??= { key: monday, days: [] };
    weeks[weekIndex].days.push({
      key: step.start,
      level: top > 0 && amountOf(step, measure) > 0 ? Math.max(1, Math.ceil((amountOf(step, measure) / top) * 4)) : 0,
      title: `${formatStep(step.start, "day", "long")}: ${displayAmount(step, measure)}`,
      selected: monday === selected,
    });
  });
  return { title: `${CALENDAR_WEEKS} weeks`, caption: CALENDAR_CAPTIONS[measure], weeks };
}

function badgesView(ladders: readonly UsageAchievementLadder[]): WeeklyView["badges"] {
  const next = nextAchievements(ladders)
    .map((tier) => ({ tier, share: tier.threshold > 0 ? Math.min(1, tier.progress / tier.threshold) : 0 }))
    .sort((left, right) => right.share - left.share)
    .slice(0, BADGES_SHOWN);
  return {
    title: "Closest to the next badge",
    link: "All →",
    rows: next.map(({ tier, share }) => ({ id: tier.id, title: tier.title, pct: formatShare(share) })),
  };
}

/** The weekly digest: the last whole week's report as one notification —
 * the same words the Weekly tab says of that week. None for a week with no
 * usage: there is nothing to tell. */
export interface WeeklyDigestView {
  /** The reported week's Monday as a day ordinal — the click opens Weekly
   * on it, and the digest is told once per it, whatever zone reads it. */
  week: number;
  title: string;
  body: string;
}

export function weeklyDigestView(rows: readonly UsageRow[], now: number): WeeklyDigestView | null {
  // The digest tells the week's money: a notification has no switch.
  const report = weekReportView(rows, now, 1, "spend");
  if (report.lines.length === 0) return null;
  const { headline, week, totals } = report;
  const change = headline.change === null ? "" : ` (${headline.change.text} ${headline.caption})`;
  // A notification has no coverage note to explain a "+": it says it.
  const money =
    totals.pricedEvents === 0
      ? "Usage on models without a known price only"
      : `${formatUsd(totals.costUsd, { approx: true })} spent${totals.unpricedTokens > 0 ? ", plus usage on models without a known price" : ""}`;
  return {
    week: week.monday,
    title: `Your week in KeepDeck · ${weekRange(week.current.from, week.current.to)}`,
    body: [`${money}${change}.`, report.lines[0]].join(" "),
  };
}
