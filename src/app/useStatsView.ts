import { useCallback, useState } from "react";
import type { SessionClaimKey } from "../domain/deck";
import type { UsageGroupKey } from "../ipc/generated/usage/UsageGroupKey";
import type { UsageGrouping } from "../ipc/generated/usage/UsageGrouping";
import type { UsageMeasure } from "../ipc/generated/usage/UsageMeasure";
import type { UsedWorkspace } from "../ipc/generated/usage/UsedWorkspace";
import { DEFAULT_BREAKDOWN_DIMENSION, DEFAULT_BREAKDOWN_ORDER, type BreakdownOrder } from "../presentation/stats/breakdownView";
import { DEFAULT_STATS_MEASURE } from "../presentation/stats/statsMeasures";
import { localDayNamed, localDayNumber } from "../presentation/stats/calendar";
import { DEFAULT_STATS_PERIOD, pickedDays, type DayDoor, type StatsPeriod, type StatsVisit } from "../presentation/stats/statsPeriods";

/** The Statistics view the reader set up: what the numbers count, the
 * period, the workspace they are narrowed to (null: every one), and how
 * Breakdown groups and orders them. */
export interface StatsView {
  measure: UsageMeasure;
  period: StatsPeriod;
  /** The day that was opened by a press on it; null once a period is picked
   * in the menu. */
  visit: StatsVisit | null;
  workspace: UsedWorkspace | null;
  /** The week Weekly reports, by its Monday's day ordinal; null follows the
   * calendar's current week. */
  week: number | null;
  dimension: UsageGrouping;
  order: BreakdownOrder;
  /** The group opened in Breakdown; its key says of which grouping, so that
   * no other one opens a group by it. */
  opened: UsageGroupKey | null;
  selectMeasure(measure: UsageMeasure): void;
  selectPeriod(period: StatsPeriod): void;
  /** Shows one day of the history, by its date, and keeps the way back. */
  openDay(date: string, from: DayDoor): void;
  /** Back from it to the period that was on show. */
  leaveDay(): void;
  selectWorkspace(workspace: UsedWorkspace | null): void;
  selectWeek(week: number | null): void;
  selectDimension(dimension: UsageGrouping): void;
  selectOrder(order: BreakdownOrder): void;
  selectOpened(group: UsageGroupKey | null): void;
}

/** What Statistics may ask the deck about a session: whether a pane holds
 * it, and bringing that pane in front. */
export interface StatsSessions {
  held(session: SessionClaimKey): boolean;
  reveal(session: SessionClaimKey): void;
}

/**
 * THE owner of the Statistics view state. Mounted at the controller beside
 * the modal router — not in the dialog — so closing and reopening the
 * dialog keeps what the reader picked; a restart starts from the defaults.
 * The router answers WHICH dialog is open and on which tab; this answers
 * what the statistics show.
 */
export function useStatsView(): StatsView {
  const [measure, selectMeasure] = useState<UsageMeasure>(DEFAULT_STATS_MEASURE);
  const [{ period, visit }, setShown] = useState<{ period: StatsPeriod; visit: StatsVisit | null }>({ period: DEFAULT_STATS_PERIOD, visit: null });
  const selectPeriod = useCallback((next: StatsPeriod) => setShown({ period: next, visit: null }), []);
  // One function for good: the chart is drawn again for a new one.
  const openDay = useCallback((date: string, from: DayDoor) => {
    const day = localDayNamed(date);
    const opened = pickedDays(day, day, { first: day, last: localDayNumber(Date.now()) });
    // From one opened day to another the way back stays that of the first: it
    // leads to what the reader picked.
    setShown((left) => ({ period: opened, visit: { from, day, period: left.visit?.period ?? left.period } }));
  }, []);
  const leaveDay = useCallback(() => setShown((shown) => ({ period: shown.visit?.period ?? shown.period, visit: null })), []);
  const [workspace, selectWorkspace] = useState<UsedWorkspace | null>(null);
  const [week, selectWeek] = useState<number | null>(null);
  const [dimension, selectDimension] = useState<UsageGrouping>(DEFAULT_BREAKDOWN_DIMENSION);
  const [order, selectOrder] = useState<BreakdownOrder>(DEFAULT_BREAKDOWN_ORDER);
  const [opened, selectOpened] = useState<UsageGroupKey | null>(null);
  return {
    measure, period, visit, workspace, week, dimension, order, opened,
    selectMeasure, selectPeriod, openDay, leaveDay, selectWorkspace, selectWeek, selectDimension, selectOrder, selectOpened,
  };
}
