import { segmentStep } from "@keepdeck/ui-kit";
import { STATS_TAB_IDS, type StatsTab } from "../../domain/usage/statsTabs";

/**
 * THE per-tab policy table — the one home of every per-tab decision the
 * dialog makes, its name included. The ids and type live in the domain
 * (statsTabs.ts) so deep-link producers can speak them; everything view-side
 * hangs off this exhaustive Record, so a new tab fails to compile until it
 * declares its label AND its data policy — and the switchboard's exhaustive
 * body switch fails until it brings a body.
 */

/** What a tab renders from. A dead ledger blocks every tab of its rows, which
 * are all-time or a week by definition. `figures` is what the core answers
 * over the period: the tab reads no row, and says itself where the period
 * holds nothing. Limits run on the provider's clock. */
export type StatsTabData =
  | "figures"
  | "all-ledger"
  | "live-accounts";

export interface StatsTabSpec {
  label: string;
  data: StatsTabData;
  /** What a period-independent tab says its numbers cover instead. */
  note?: string;
  /** The tab's numbers narrow to the workspace the reader picked. */
  scoped?: true;
  /** The tab counts in the measure the reader picked: money, or tokens. */
  measured?: true;
  /** The tab scrolls its own rows: the panel lays it out in the room left
   * under a warning, instead of scrolling it by the warning's height. */
  fills?: true;
}

export const TAB_SPECS: Record<StatsTab, StatsTabSpec> = {
  overview: { label: "Overview", data: "figures", scoped: true, measured: true },
  limits: { label: "Limits", data: "live-accounts", note: "Account-wide · each window runs on its provider's clock" },
  weekly: { label: "Weekly", data: "all-ledger", note: "Calendar weeks, local time · all workspaces", measured: true },
  breakdown: { label: "Breakdown", data: "figures", scoped: true, measured: true, fills: true },
  achievements: { label: "Achievements", data: "all-ledger", note: "All time · all workspaces" },
};

/** The usage counted twice, in the place of a tab: all of the ledger's. */
const REPAIR_SPEC: Omit<StatsTabSpec, "label"> = { data: "all-ledger", note: TAB_SPECS.achievements.note };

/** What holds for the panel on show: the tab's, or that of the usage counted
 * twice while it stands in the tab's place. */
export function panelSpec(tab: StatsTab, repairing: boolean): Omit<StatsTabSpec, "label"> {
  return repairing ? REPAIR_SPEC : TAB_SPECS[tab];
}

/** Whether the panel is independent of the period: it is unless the core
 * answers it. */
export function periodless(tab: StatsTab, repairing = false): boolean {
  return panelSpec(tab, repairing).data !== "figures";
}

/** The tab an arrow key selects from `current`: the next or previous one,
 * wrapping, and the ends on Home and End — the strip's one traversal,
 * shared with every row of choices (ui-kit segmentStep). Null for any other
 * key. */
export function statsTabStep(current: StatsTab, key: string): StatsTab | null {
  const next = segmentStep(key, STATS_TAB_IDS.indexOf(current), STATS_TAB_IDS.map(() => false));
  return next === null ? null : (STATS_TAB_IDS[next] ?? null);
}
