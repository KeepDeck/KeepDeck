import type { LimitsPeaks } from "../../ipc/generated/limits/LimitsPeaks";
import type { UsageAwards } from "../../ipc/generated/usage/UsageAwards";
import type { UsageGroup } from "../../ipc/generated/usage/UsageGroup";
import type { UsageMeasure } from "../../ipc/generated/usage/UsageMeasure";
import type { UsagePart } from "../../ipc/generated/usage/UsagePart";
import type { UsageReply } from "../../ipc/generated/usage/UsageReply";
import type { UsageSum } from "../../ipc/generated/usage/UsageSum";
import { formatLocalDay, formatToldStep } from "../format";
import { formatPct, formatShare, formatTokens, formatUsd } from "../usage/format";
import { windowKey, windowNames, type WindowName } from "../usage/limitWindows";
import { achievementShare } from "./achievementCaptions";
import { awardName } from "./awardNames";
import { localDayNamed, localDayNumber } from "./calendar";
import { noUsageLine, type ComparedView } from "./comparisonWords";
import { cursorStep } from "./cursorStep";
import { NO_RECORDS_YET } from "./dayPicker";
import { groupNames } from "./groupNames";
import { partCost } from "./statsCost";
import { nothingToDraw, sumAmount, sumValue, usedAmount } from "./statsMeasures";
import { dayOpens } from "./statsPeriods";
import type { GroupName } from "./statsNames";
import { groupId } from "./usageGroups";
import { awardsOf, CALENDAR_WEEKS, groupsOf, rhythmOf, shortList, timelineOf, totalsOf, type Answered } from "./usageQuestions";
import { leadingSentences, sessionsSentence, weekCompared, weekDays, weekSpoken } from "./weekWords";
import { workspaceNames, type DeckWorkspace } from "./workspaceNames";

/**
 * The Weekly tab, settled: one calendar week as a report in the reader's
 * measure — its amount against the week before, what it went on in plain
 * sentences, where it sits among the recent weeks, its rhythm, the fullest
 * limit readings seen in it, and (this week) the badges nearest to falling.
 * It words what the core answered and adds nothing up; how dark a square and
 * how tall a bar is drawn is settled here.
 */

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

/** The week on show, by its own first and last day: a running one's last is
 * today. */
export interface WeekShown {
  first: string;
  last: string;
  over: boolean;
}

/** A day of the calendar. */
export interface SquareView {
  /** Its date. */
  key: string;
  level: number;
  title: string;
  /** Of the week on show. */
  selected: boolean;
  /** A press on it opens the day: not one before the first record. */
  opens: boolean;
}

export interface WeeklyView {
  week: WeekShown;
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
  headline: ComparedView & { label: string; value: string };
  lines: string[];
  calendar: { title: string; caption: string; weeks: { key: string; days: SquareView[] }[] };
  rhythm: BarsView[];
  /** `empty` is said in place of the rows of a week with no usage. */
  lists: { title: string; rows: WeeklyListRowView[]; empty: string | null }[];
  /** Of the running week alone: how near a badge is, is about now. */
  badges: BadgesView | null;
}

export interface PeaksView {
  title: string;
  rows: { key: string; label: string; since: string | null; pct: string }[];
  /** Said in place of the rows. */
  empty: string | null;
  /** Which limits are missing because nothing was known of them yet. */
  later: string | null;
}

export interface BadgesView {
  title: string;
  link: string;
  /** Said in place of the rows until they are known. */
  loading: string | null;
  rows: { id: string; title: string; pct: string }[];
}

/** Exhaustive: a new measure names its own or fails to compile. */
const HEADLINES: Record<UsageMeasure, [thatWeek: string, thisWeek: string]> = {
  spend: ["Spent that week", "Spent this week"],
  tokens: ["Tokens that week", "Tokens this week"],
};

/** Null where one of the answers it is made of is missing. Every word goes by
 * what the answer was asked, for the reader may have picked something else
 * since. */
export function weeklyView(reply: UsageReply, deck: readonly DeckWorkspace[]): WeeklyView | null {
  const [totals, models, teams] = [totalsOf(reply), groupsOf(reply, "model"), groupsOf(reply, "team")];
  const [rhythm, calendar, awards] = [rhythmOf(reply), timelineOf(reply), awardsOf(reply)];
  const week = totals?.week ?? null;
  if (totals === null || week === null || models === null || teams === null || rhythm === null || calendar === null) return null;
  const { sum } = totals.found;
  const { measure } = totals.question;
  const { first, last } = totals;
  const { over } = week;
  // A week with no usage says so in words, never as empty cards.
  const noUsage = totals.used ? null : noUsageLine(weekSpoken(totals));
  const undrawn = nothingToDraw(noUsage, sum.all.costUsd !== null, measure);
  return {
    week: { first, last, over },
    nav: {
      label: over ? weekDays(first, last) : `This week · ${formatToldStep(first, null)} – today`,
      older: week.before === null ? null : { week: localDayNamed(week.before) },
      newer: over ? { week: week.after === null ? null : localDayNamed(week.after) } : null,
      olderLabel: "Earlier week",
      newerLabel: "Later week",
    },
    headline: { label: HEADLINES[measure][over ? 0 : 1], value: usedAmount(sum, measure), ...weekCompared(totals) },
    lines: totals.used
      ? [cacheLine(sum, measure), leadingSentences(totals, models), savedLine(sum, measure), sessionsSentence(totals, rhythm.found.busiest)].filter((line) => line !== null)
      : [],
    calendar: calendarView(calendar, week.monday, reply.ledgerSince),
    rhythm: [
      { title: "By day", bars: bars(rhythm.found.weekdays, (i) => DAYS[i] ?? "", measure), labelled: true, empty: undrawn },
      { title: "By hour, local time", bars: bars(rhythm.found.hours, (i) => `${i}:00`, measure), labelled: false, empty: undrawn },
    ],
    lists: [list("Teams", teams, deck, calendar.last, noUsage), list("Models", models, deck, calendar.last, noUsage)],
    badges: over || awards === null ? null : badgesView(awards.found.awards),
  };
}

/** What was read back from the cache and what was written to it: the first
 * is most of all tokens and in neither the headline's nor the bars' of them,
 * the second a part of both that is named nowhere else. A cost nobody knows
 * is left out, and so is, in money, all that has none. */
function cacheLine({ classes, all }: UsageSum, measure: UsageMeasure): string | null {
  const [reads, writes] = [classes.cacheReads, classes.cacheWrites];
  if (measure === "spend") {
    const [read, written] = [knownCost(reads), knownCost(writes)];
    const share = reads.costUsd !== null && all.costUsd !== null && all.costUsd > 0 ? `, ${formatShare(reads.costUsd / all.costUsd)}` : "";
    const said = [read === null ? null : `cache reads ${read}${share}`, written === null ? null : `cache writes ${written}`].filter((part) => part !== null);
    return said.length === 0 ? null : `Of it ${said.join(share === "" ? " and " : ", and ")}`;
  }
  const amount = (part: UsagePart, share = "") => [formatTokens(part.tokens) + share, knownCost(part)].filter((words) => words !== null).join(", ");
  const said = [
    reads.tokens > 0 ? `cache reads ${amount(reads, `, ${formatShare(reads.tokens / all.tokens)} of all tokens`)}` : null,
    writes.tokens > 0 ? `cache writes ${amount(writes)}` : null,
  ].filter((part) => part !== null);
  return said.length === 0 ? null : said.join("; ").replace(/^c/, "C");
}

function knownCost(part: UsagePart): string | null {
  return part.tokens > 0 && part.costUsd !== null ? partCost(part) : null;
}

/** What the cache saved is money; said only where money is counted. */
function savedLine({ savedUsd }: UsageSum, measure: UsageMeasure): string | null {
  if (measure !== "spend" || savedUsd === null || savedUsd <= 0) return null;
  return `Cache reads cost ${formatUsd(savedUsd, { approx: true })} less than the same tokens would have as input, at list price.`;
}

/** Each limit's highest reading in the week, the fullest first. One known
 * only since a day in it says so: it may have been higher before. Limits are
 * told apart, but not by their provider's own names for them: such a name
 * here may be an earlier one than on the Limits tab.
 *
 * While it is not all read, nothing is said of what is missing: it may come
 * to light yet. */
export function peaksView(known: LimitsPeaks | null, week: WeekShown): PeaksView {
  const peaks = [...(known?.peaks ?? [])].sort((left, right) => right.usedPct - left.usedPct);
  const later = known?.laterKnown ?? [];
  // Rows and line in one call: a name in one may be another's in the other.
  const nameOf = windowNames([...peaks, ...later]);
  const label = (window: WindowName) => `${window.agent} ${nameOf(window, "long")}`;
  const allRead = known !== null && known.laterKnown !== null;
  return {
    title: "Limits — highest readings",
    rows: peaks.map((peak) => ({
      key: windowKey(peak),
      label: label(peak),
      since: localDayNumber(peak.coveredSince) > localDayNamed(week.first) ? `since ${formatLocalDay(peak.coveredSince)}` : null,
      pct: formatPct(peak.usedPct, "used"),
    })),
    empty: allRead && peaks.length === 0 ? noPeaks(known.knownSince, week) : null,
    later:
      allRead && week.over && later.length > 0 && knownBy(known.knownSince, week)
        ? `Not recorded yet that week: ${later.map((limit) => `${label(limit)} (from ${formatLocalDay(limit.coveredSince)})`).join(", ")}.`
        : null,
  };
}

/** Whether any limit was known by the end of the week. */
const knownBy = (knownSince: number | null, week: WeekShown) => knownSince !== null && localDayNumber(knownSince) <= localDayNamed(week.last);

/** Why a week shows no reading: it is running and has none yet, it had none,
 * or it was before any that are known. */
function noPeaks(knownSince: number | null, week: WeekShown): string {
  if (!week.over) return "No limit readings yet this week.";
  return knownBy(knownSince, week) ? "No limit readings that week." : "Readings for this week are no longer kept.";
}

/** What a calendar square stands for, by measure. */
const CALENDAR_CAPTIONS: Record<UsageMeasure, string> = {
  spend: "each square is a day's spend",
  tokens: "each square is a day's tokens",
};

/** The first groups, by the names Breakdown gives them, and the rest as one.
 * `today` is the calendar's, not the last day of a week that is over.
 * No session stands in these lists, so no agent is needed to name one. */
function list(title: string, { found, question: { measure } }: Answered<"groups">, deck: readonly DeckWorkspace[], today: string, empty: string | null): WeeklyView["lists"][number] {
  const groups = shortList(found);
  const nameOf = groupNames(groups, { workspaces: workspaceNames(groups.flatMap(teamsWorkspace), deck, today), agents: [], today });
  const rows = groups.map((group): WeeklyListRowView => ({
    key: groupId(group.of),
    ...nameOf(group),
    share: group.share === null ? "" : formatShare(group.share),
    amount: sumAmount(group.sum, measure),
    folded: false,
  }));
  if (found.rest !== null) {
    rows.push({ key: "\0more", name: `${found.rest.groups} more`, source: null, share: "", amount: sumAmount(found.rest.sum, measure), folded: true });
  }
  return { title, empty, rows };
}

const teamsWorkspace = ({ of }: UsageGroup) => (of.kind === "team" ? [of.workspace] : []);

function bars(sums: readonly UsageSum[], labelOf: (index: number) => string, measure: UsageMeasure): BarView[] {
  const top = Math.max(...sums.map((sum) => sumValue(sum, measure)), 0);
  return sums.map((sum, index) => {
    const amount = sumValue(sum, measure);
    return {
      label: labelOf(index),
      height: top > 0 && amount > 0 ? Math.max(amount / top, 0.02) : 0,
      // In money "—" for unpriced usage alone, "+" beside it.
      title: `${labelOf(index)}: ${usedAmount(sum, measure)}`,
    };
  });
}

/** The recent weeks, a square per day shaded by its amount — five levels,
 * the darkest the busiest day shown; the selected week outlined. The first
 * day told is a Monday. */
function calendarView({ found: { steps }, question: { measure } }: Answered<"timeline">, selected: string, since: string | null): WeeklyView["calendar"] {
  const top = Math.max(...steps.map(({ sum }) => sumValue(sum, measure)), 0);
  const weeks: WeeklyView["calendar"]["weeks"] = [];
  steps.forEach(({ day, sum }, index) => {
    if (index % 7 === 0) weeks.push({ key: day, days: [] });
    const week = weeks[weeks.length - 1];
    const amount = sumValue(sum, measure);
    const opens = dayOpens(day, since);
    week?.days.push({
      key: day,
      level: top > 0 && amount > 0 ? Math.max(1, Math.ceil((amount / top) * 4)) : 0,
      title: opens ? `${formatToldStep(day, null, "long")}: ${usedAmount(sum, measure)}` : NO_RECORDS_YET,
      selected: week.key === selected,
      opens,
    });
  });
  return { title: `${CALENDAR_WEEKS} weeks`, caption: CALENDAR_CAPTIONS[measure], weeks };
}

/** The square a key goes to from the one at `at` of `count` that open: they
 * run down each week, and a week is a column. */
export function squareStep(key: string, at: number, count: number): number | null {
  return cursorStep(key, { first: 0, last: count - 1 }, { ArrowUp: at - 1, ArrowDown: at + 1, ArrowLeft: at - 7, ArrowRight: at + 7 });
}

/** The badges nearest to falling, as of now; none while it is not known what
 * was won. */
export function badgesView(awards: UsageAwards | null): BadgesView {
  const tiers = new Map(awards?.ladders.flatMap(({ value, tiers }) => tiers.map(({ award }) => [award.id, { award, value }])));
  const rows = (awards?.nearest ?? []).slice(0, BADGES_SHOWN).flatMap((id) => {
    const tier = tiers.get(id);
    return tier ? [{ id, title: awardName(tier.award), pct: formatShare(achievementShare({ progress: tier.value, threshold: tier.award.threshold })) }] : [];
  });
  return { title: "Closest to the next badge", link: "All →", loading: awards === null ? "Loading…" : null, rows };
}
