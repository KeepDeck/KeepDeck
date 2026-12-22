import type { LedgerStatus } from "../../ipc/generated/usage/LedgerStatus";
import { ledgerNotice, ledgerTroubleWords, waitingWords } from "./ledgerWords";
import { formatLocalDay } from "../format";
import type { UsageRow } from "../../domain/usage/history/event";
import { rowsIn, rowsOf } from "../../domain/usage/stats/fold";
import { statsSpans, type StatsPeriod } from "../../domain/usage/stats/period";
import { STATS_MEASURES, type StatsMeasure } from "../../domain/usage/stats/measure";
import { STATS_TAB_IDS, type StatsTab } from "../../domain/usage/statsTabs";
import type { WorkspaceIdentity } from "../../domain/usage/workspaceIdentity";
import { MEASURE_LABELS } from "./statsMeasures";
import { PERIOD_LABELS, USAGE_PERIODS } from "./statsPeriods";
import { periodless, TAB_SPECS } from "./statsTabs";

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
  /** What the numbers below cover: the period's calendar days, or the
   * tab's own note on its clock; none for a tab with neither. */
  range: string | null;
  /** What the numbers count — the first lens. */
  measure: LensView<StatsMeasure>;
  /** Over which days — the last. */
  period: LensView<StatsPeriod>;
  tabs: { id: StatsTab; label: string; active: boolean }[];
}

/** The period's calendar days, as the header names them. */
export function periodRange(period: StatsPeriod, now: number): string {
  if (period === "all") return "All time";
  if (period === 1) return `Today, ${formatLocalDay(now)}`;
  return `${formatLocalDay(statsSpans(period, now).current.from)} – ${formatLocalDay(now)}`;
}

export function statsHeaderView(tab: StatsTab, period: StatsPeriod, now: number, measure: StatsMeasure): StatsHeaderView {
  return {
    range: periodless(tab) ? (TAB_SPECS[tab].note ?? null) : periodRange(period, now),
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
  | { kind: "unavailable"; text: string }
  | { kind: "empty"; warning: string | null; text: string }
  | { kind: "tab"; tab: StatsTab; warning: string | null; fills: boolean };

export function statsPanelView(tab: StatsTab, history: StatsHistoryState, scope: StatsPanelScope): StatsPanelView {
  if (!history.ready) return { kind: "loading", text: "Loading usage history…" };
  const trouble = history.status?.trouble ?? null;
  const spec = TAB_SPECS[tab];
  const dead = trouble !== null && history.rows.length === 0;
  if (dead && spec.data !== "live-accounts") {
    const waiting = history.status && waitingWords(history.status);
    const why = `Usage history is unavailable: ${ledgerTroubleWords(trouble, scope.backups)}`;
    return { kind: "unavailable", text: waiting ? `${why} ${waiting}` : why };
  }
  const warning = history.status && !dead ? ledgerNotice(history.status, scope.backups) : null;
  // Empty means empty WHERE THE TAB LOOKS: inside the workspace it narrows
  // to, over the period's calendar days.
  if (spec.data === "period-ledger") {
    const rows = rowsOf(history.rows, spec.scoped === true ? scope.workspace : null);
    if (rowsIn(rows, statsSpans(scope.period, scope.now).current).length === 0) {
      return { kind: "empty", warning, text: "No usage recorded in this period yet." };
    }
  }
  return { kind: "tab", tab, warning, fills: spec.fills === true };
}
