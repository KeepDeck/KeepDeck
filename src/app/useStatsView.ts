import { useState } from "react";
import type { SessionClaimKey } from "../domain/deck";
import type { StatsMeasure } from "../domain/usage/stats/measure";
import type { StatsPeriod } from "../domain/usage/stats/period";
import type { UsageGroupKey } from "../ipc/generated/usage/UsageGroupKey";
import type { UsageGrouping } from "../ipc/generated/usage/UsageGrouping";
import type { UsedWorkspace } from "../ipc/generated/usage/UsedWorkspace";
import { DEFAULT_BREAKDOWN_DIMENSION, DEFAULT_BREAKDOWN_ORDER, type BreakdownOrder } from "../presentation/stats/breakdownView";
import { DEFAULT_STATS_MEASURE } from "../presentation/stats/statsMeasures";
import { DEFAULT_STATS_PERIOD } from "../presentation/stats/statsPeriods";

/** The Statistics view the reader set up: what the numbers count, the
 * period, the workspace they are narrowed to (null: every one), and how
 * Breakdown groups and orders them. */
export interface StatsView {
  measure: StatsMeasure;
  period: StatsPeriod;
  workspace: UsedWorkspace | null;
  /** The week Weekly reports, by its Monday's day ordinal; null follows the
   * calendar's current week. */
  week: number | null;
  dimension: UsageGrouping;
  order: BreakdownOrder;
  /** The group opened in Breakdown; its key says of which grouping, so that
   * no other one opens a group by it. */
  opened: UsageGroupKey | null;
  selectMeasure(measure: StatsMeasure): void;
  selectPeriod(period: StatsPeriod): void;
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
  const [measure, selectMeasure] = useState<StatsMeasure>(DEFAULT_STATS_MEASURE);
  const [period, selectPeriod] = useState<StatsPeriod>(DEFAULT_STATS_PERIOD);
  const [workspace, selectWorkspace] = useState<UsedWorkspace | null>(null);
  const [week, selectWeek] = useState<number | null>(null);
  const [dimension, selectDimension] = useState<UsageGrouping>(DEFAULT_BREAKDOWN_DIMENSION);
  const [order, selectOrder] = useState<BreakdownOrder>(DEFAULT_BREAKDOWN_ORDER);
  const [opened, selectOpened] = useState<UsageGroupKey | null>(null);
  return {
    measure, period, workspace, week, dimension, order, opened,
    selectMeasure, selectPeriod, selectWorkspace, selectWeek, selectDimension, selectOrder, selectOpened,
  };
}
