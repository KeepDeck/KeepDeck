import type { StatsMeasure } from "../../domain/usage/stats/measure";
import type { StatsPeriod } from "../../domain/usage/stats/period";
import type { StatsTab } from "../../domain/usage/statsTabs";
import type { UsageAnswer } from "../../ipc/generated/usage/UsageAnswer";
import type { UsageFound } from "../../ipc/generated/usage/UsageFound";
import type { UsagePeriod } from "../../ipc/generated/usage/UsagePeriod";
import type { UsageQuestion } from "../../ipc/generated/usage/UsageQuestion";
import type { UsageReply } from "../../ipc/generated/usage/UsageReply";
import type { WorkspaceIdentity } from "../../ipc/generated/usage/WorkspaceIdentity";
import { TAB_SPECS } from "./statsTabs";

/**
 * What a tab of Statistics asks the core for, and which answer is whose.
 */

export function spanOf(period: StatsPeriod): UsagePeriod {
  if (period === "all") return { kind: "all" };
  return period === 1 ? { kind: "today" } : { kind: "last", days: period };
}

/** Everything the tab shows of the figures, asked together. A tab that
 * narrows to a workspace asks for the menu too while it is shut: it would
 * open empty otherwise. */
export function tabQuestions(
  tab: StatsTab,
  picked: { period: StatsPeriod; workspace: WorkspaceIdentity | null; measure: StatsMeasure },
): UsageQuestion[] {
  const span = spanOf(picked.period);
  return TAB_SPECS[tab].scoped === true ? [{ kind: "menu", span, measure: picked.measure }] : [];
}

/** An answer of one kind, with what it found. */
export type Answered<K extends UsageFound["kind"]> = Omit<UsageAnswer, "found"> & { found: Extract<UsageFound, { kind: K }> };

/** The workspaces to choose from. */
export function menuOf(reply: UsageReply | null): Answered<"menu"> | null {
  return reply?.answers.find((answer): answer is Answered<"menu"> => answer.found.kind === "menu") ?? null;
}
