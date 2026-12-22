import type { LedgerStatus } from "../../ipc/generated/usage/LedgerStatus";
import type { LedgerTrouble } from "../../ipc/generated/usage/LedgerTrouble";
import type { UsageReply } from "../../ipc/generated/usage/UsageReply";
import { ledgerNotice, ledgerTroubleWords, NO_FIGURES, oldFiguresWords, waitingWords } from "./ledgerWords";
import { formatDays } from "../format";
import type { UsageRow } from "../../domain/usage/history/event";
import { rowsIn, rowsOf } from "../../domain/usage/stats/fold";
import { statsSpans, type StatsPeriod } from "../../domain/usage/stats/period";
import { STATS_MEASURES, type StatsMeasure } from "../../domain/usage/stats/measure";
import { STATS_TAB_IDS, type StatsTab } from "../../domain/usage/statsTabs";
import type { WorkspaceIdentity } from "../../domain/usage/workspaceIdentity";
import { MEASURE_LABELS } from "./statsMeasures";
import { PERIOD_LABELS, USAGE_PERIODS } from "./statsPeriods";
import { periodless, TAB_SPECS } from "./statsTabs";
import { isReplyOf, totalsOf, type FiguresTab } from "./usageQuestions";

/**
 * The Statistics dialog's shell, settled: its words, the period switcher,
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
  periodGroup: "Statistics period",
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
  measure: LensView<StatsMeasure>;
  /** Over which days — the last. */
  period: LensView<StatsPeriod>;
  tabs: { id: StatsTab; label: string; active: boolean }[];
}

/** What the numbers below cover: the days of the answer on show where the core
 * tells them, or the tab's own note; none where there is nothing to say yet.
 * Overview says how many sessions there were too, for it has no other place
 * that does. */
export function statsRange(tab: StatsTab, reply: UsageReply | null): string | null {
  if (TAB_SPECS[tab].data !== "figures") return TAB_SPECS[tab].note ?? null;
  return answeredRange(reply, tab === "overview");
}

/** All of one answer, so that a new pick never stands beside an old number. */
function answeredRange(reply: UsageReply | null, withSessions: boolean): string | null {
  const totals = totalsOf(reply);
  if (totals === null) return null;
  const { first, last, used } = totals;
  const { span } = totals.question;
  const days = span.kind === "all" ? "All time" : `${span.kind === "today" ? "Today, " : ""}${formatDays(first, last, "–", last)}`;
  if (!used || !withSessions) return days;
  const { sessions } = totals.found.sum;
  return `${days} · ${sessions.toLocaleString("en-US")} ${sessions === 1 ? "session" : "sessions"}`;
}

export function statsHeaderView(tab: StatsTab, period: StatsPeriod, measure: StatsMeasure): StatsHeaderView {
  return {
    measure: {
      label: STATS_DIALOG.measureGroup,
      idle: TAB_SPECS[tab].measured !== true,
      choices: STATS_MEASURES.map((candidate) => ({
        key: candidate,
        label: MEASURE_LABELS[candidate],
        active: candidate === measure,
        value: candidate,
      })),
    },
    period: {
      label: STATS_DIALOG.periodGroup,
      idle: periodless(tab),
      choices: USAGE_PERIODS.map((candidate) => ({
        key: String(candidate),
        label: PERIOD_LABELS[candidate],
        active: candidate === period,
        value: candidate,
      })),
    },
    tabs: STATS_TAB_IDS.map((id) => ({ id, label: TAB_SPECS[id].label, active: id === tab })),
  };
}

/** What the dialog knows of the ledger as it renders a tab: whether it
 * loaded, what went wrong, and its rows. */
export interface StatsHistoryState {
  ready: boolean;
  status: LedgerStatus | null;
  rows: readonly UsageRow[];
}

/** What the reader set the numbers to: the period and, for a tab that
 * narrows to one, the workspace. */
export interface StatsPanelScope {
  period: StatsPeriod;
  now: number;
  workspace: WorkspaceIdentity | null;
  /** Whether copies of the history are listed in the dialog. */
  backups: boolean;
}

/**
 * The tab panel's state. Two gates, both read off the tab's data policy,
 * never a hand-listed tab: a dead ledger (in trouble and no row at all)
 * blocks every ledger-backed tab — Limits renders from the independent
 * account snapshot regardless — and an empty period blocks only a tab whose
 * whole body is period-scoped. What the ledger has to say beside its figures
 * (`ledgerWords`) stands above whatever shows,
 * and a tab that scrolls its own rows fills what room the warning leaves.
 */
export type StatsPanelView =
  | { kind: "loading"; text: string }
  /** Asked, and not answered yet: a moment, so nothing is said. */
  | { kind: "pending" }
  | { kind: "unavailable"; text: string }
  | { kind: "empty"; warning: string | null; text: string }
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
 * answer another tab left is none of its. */
export function figuresPanelView(tab: FiguresTab, figures: StatsFigures, status: LedgerStatus | null, backups: boolean): StatsPanelView {
  const { current, failedAt } = figures;
  const reply = figures.reply !== null && isReplyOf(tab, figures.reply) ? figures.reply : null;
  const trouble = status?.trouble ?? null;
  if (status !== null && trouble !== null && (reply === null || reply.ledgerSince === null)) return unavailable(status, trouble, backups);
  if (reply === null) {
    if (failedAt !== null) return { kind: "unavailable", text: NO_FIGURES };
    return status === null || status.loading ? LOADING : { kind: "pending" };
  }
  const said = [status && ledgerNotice(status, backups), failedAt === null ? null : oldFiguresWords(reply.now, failedAt)].filter((words) => words !== null);
  return { kind: "tab", tab, warning: said.length === 0 ? null : said.join(" "), fills: TAB_SPECS[tab].fills === true, old: !current };
}

export function statsPanelView(tab: StatsTab, history: StatsHistoryState, scope: StatsPanelScope): StatsPanelView {
  if (!history.ready) return LOADING;
  const trouble = history.status?.trouble ?? null;
  const spec = TAB_SPECS[tab];
  const dead = trouble !== null && history.rows.length === 0;
  if (history.status && dead && spec.data !== "live-accounts") return unavailable(history.status, trouble, scope.backups);
  const warning = history.status && !dead ? ledgerNotice(history.status, scope.backups) : null;
  // Empty means empty WHERE THE TAB LOOKS: inside the workspace it narrows
  // to, over the period's calendar days.
  if (spec.data === "period-ledger") {
    const rows = rowsOf(history.rows, spec.scoped === true ? scope.workspace : null);
    if (rowsIn(rows, statsSpans(scope.period, scope.now).current).length === 0) {
      return { kind: "empty", warning, text: "No usage recorded in this period yet." };
    }
  }
  return { kind: "tab", tab, warning, fills: spec.fills === true, old: false };
}
