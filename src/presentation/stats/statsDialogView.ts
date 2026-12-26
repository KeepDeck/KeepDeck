import type { LedgerStatus } from "../../ipc/generated/usage/LedgerStatus";
import type { LedgerTrouble } from "../../ipc/generated/usage/LedgerTrouble";
import type { UsageMeasure } from "../../ipc/generated/usage/UsageMeasure";
import type { UsageReply } from "../../ipc/generated/usage/UsageReply";
import { ledgerNotice, ledgerTroubleWords, noAwardsWords, NO_FIGURES, oldFiguresWords, waitingWords } from "./ledgerWords";
import { formatDays, formatWeekday } from "../format";
import { localDayName, localDayNamed, localDayNumber, type LocalDayNumber } from "./calendar";
import { periodMenuView, type PeriodMenuView } from "./dayPicker";
import { STATS_TAB_IDS, type StatsTab } from "../../domain/usage/statsTabs";
import { MEASURE_LABELS, STATS_MEASURES } from "./statsMeasures";
import { periodName, type DaySpan, type StatsPeriod, type StatsVisit } from "./statsPeriods";
import { panelSpec, periodless, TAB_SPECS } from "./statsTabs";
import { awardsOf, totalsOf, type FiguresTab } from "./usageQuestions";

/**
 * The Statistics dialog's shell, settled: its words, the period menu,
 * the tab strip, and what the tab panel shows before a tab body — loading,
 * a dead ledger, an empty period, a partial-history warning. The component
 * wires state and focus; it decides none of this.
 */

/** The dialog frame's words. */
export const STATS_DIALOG = {
  title: "Statistics",
  close: "Close statistics",
  done: "Done",
  measureGroup: "What the statistics count",
  tabList: "Statistics sections",
} as const;

/** One of the header's lenses: a named row of choices that idles on a tab
 * that never reads it — disabled, not hidden: hiding would jump the header
 * layout. */
export interface LensView<T> {
  label: string;
  idle: boolean;
  choices: { key: string; label: string; active: boolean; value: T }[];
}

export interface StatsHeaderView {
  /** What the numbers count — the first lens. */
  measure: LensView<UsageMeasure>;
  /** Over which days — the last. */
  period: PeriodMenuView;
  tabs: { id: StatsTab; label: string; active: boolean }[];
}

/** What the numbers below cover: the days of the answer on show where the core
 * tells them, or the tab's own note; none where there is nothing to say yet.
 * Overview says how many sessions there were too, for it has no other place
 * that does. `today` is the reader's, which an answer may outlive.
 * `repairing`: the usage counted twice stands in the tab's place. */
export function statsRange(tab: StatsTab, reply: UsageReply | null, today: LocalDayNumber, repairing = false): string | null {
  if (periodless(tab, repairing)) return panelSpec(tab, repairing).note ?? null;
  return answeredRange(reply, today, tab === "overview");
}

/** All of one answer, so that a new pick never stands beside an old number. */
function answeredRange(reply: UsageReply | null, today: LocalDayNumber, withSessions: boolean): string | null {
  const totals = totalsOf(reply);
  if (totals === null) return null;
  const { first, last, used } = totals;
  const days = totals.question.span.kind === "all" ? "All time" : daysSaid(first, last, today);
  if (!used || !withSessions) return days;
  const { sessions } = totals.found.sum;
  return `${days} · ${sessions.toLocaleString("en-US")} ${sessions === 1 ? "session" : "sessions"}`;
}

/** "8 – 14 Dec"; of a single day also which one it is: "Wed, 16 Dec". */
function daysSaid(first: string, last: string, today: LocalDayNumber): string {
  const days = formatDays(first, last, "–", localDayName(today));
  if (first !== last) return days;
  const ago = today - localDayNamed(first);
  return `${ago === 0 ? "Today" : ago === 1 ? "Yesterday" : formatWeekday(first)}, ${days}`;
}

/** The days there are to pick from: from the ledger's first to today. Of an
 * empty ledger, or while it is not known, today alone. */
export function daysThereAre(reply: UsageReply | null, now: number): DaySpan {
  const today = localDayNumber(now);
  const since = reply?.ledgerSince ?? null;
  const first = since === null ? today : localDayNamed(since);
  return { first: first < today ? first : today, last: today };
}

/** The way back from a day that was opened by a press on it, where the panel
 * goes by the period at all. */
export function backLink(visit: StatsVisit | null, tab: StatsTab, today: LocalDayNumber, repairing = false): string | null {
  if (visit === null || periodless(tab, repairing)) return null;
  return `← ${visit.from === "weekly" ? TAB_SPECS.weekly.label : periodName(visit.period, today)}`;
}

export function statsHeaderView(tab: StatsTab, period: StatsPeriod, measure: UsageMeasure, today: LocalDayNumber, repairing = false): StatsHeaderView {
  return {
    measure: {
      label: STATS_DIALOG.measureGroup,
      idle: panelSpec(tab, repairing).measured !== true,
      choices: STATS_MEASURES.map((candidate) => ({
        key: candidate,
        label: MEASURE_LABELS[candidate],
        active: candidate === measure,
        value: candidate,
      })),
    },
    period: periodMenuView(period, today, periodless(tab, repairing)),
    tabs: STATS_TAB_IDS.map((id) => ({ id, label: TAB_SPECS[id].label, active: id === tab })),
  };
}

/**
 * The tab panel's state. A dead ledger (in trouble and no row at all) blocks
 * every tab but Limits, which stands apart from it. What the ledger has to
 * say beside its figures (`ledgerWords`) stands above whatever shows, and a
 * tab that scrolls its own rows fills what room the warning leaves.
 */
export type StatsPanelView =
  | { kind: "loading"; text: string }
  /** Asked, and not answered yet: a moment, so nothing is said. */
  | { kind: "pending" }
  | { kind: "unavailable"; text: string }
  /** `old`: what it shows still answers what was picked before. */
  | { kind: "tab"; tab: StatsTab; warning: string | null; fills: boolean; old: boolean };

/** The words of a history that cannot be used at all. */
function unavailable(status: LedgerStatus, trouble: LedgerTrouble, backups: boolean): StatsPanelView {
  const waiting = waitingWords(status);
  const why = `Usage history is unavailable: ${ledgerTroubleWords(trouble, backups)}`;
  return { kind: "unavailable", text: waiting ? `${why} ${waiting}` : why };
}

const LOADING: StatsPanelView = { kind: "loading", text: "Loading usage history…" };

/** What the dialog knows of the core's figures as it renders a tab. */
export interface StatsFigures {
  reply: UsageReply | null;
  /** Whether `reply` answers what is picked now. */
  current: boolean;
  failedAt: number | null;
}

/** The panel of a tab the core's answers fill. An answer stays on screen when
 * a later one could not be had, and the warning says from when it is. The
 * badges are answered before it is known what was won: they load on then.
 * `backups`: whether copies of the history are listed in the dialog. */
export function figuresPanelView(tab: FiguresTab, figures: StatsFigures, status: LedgerStatus | null, backups: boolean): StatsPanelView {
  const { reply, current, failedAt } = figures;
  const trouble = status?.trouble ?? null;
  if (status !== null && trouble !== null && (reply === null || reply.ledgerSince === null)) return unavailable(status, trouble, backups);
  if (reply === null) {
    if (failedAt !== null) return { kind: "unavailable", text: NO_FIGURES };
    return status === null || status.loading ? LOADING : { kind: "pending" };
  }
  if (tab === "achievements" && (awardsOf(reply)?.found.awards ?? null) === null) {
    const words = noAwardsWords(status);
    return words === null ? LOADING : { kind: "unavailable", text: words };
  }
  const said = [status && ledgerNotice(status, backups), failedAt === null ? null : oldFiguresWords(reply.now, failedAt)].filter((words) => words !== null);
  return { kind: "tab", tab, warning: said.length === 0 ? null : said.join(" "), fills: TAB_SPECS[tab].fills === true, old: !current };
}

/** The panel of Limits, which waits for no usage: the limits have a source and
 * a loading text of their own. What the ledger has to say stands above them
 * all the same, for the hover names usage. */
export function limitsPanelView(status: LedgerStatus | null, backups: boolean): StatsPanelView {
  return { kind: "tab", tab: "limits", warning: status && ledgerNotice(status, backups), fills: false, old: false };
}
