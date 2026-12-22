import type { UsageCall } from "@keepdeck/plugin-api";
import { onUsageReport } from "../ipc/usage";
import type { UsageLane, UsageLaneContext } from "./usageChannelSource";
import { createVerifiedPaneReports } from "./verifiedPaneReports";

/** Where a verified report's calls and named stores go. */
export interface UsageReportRoutes {
  book(paneId: string, calls: readonly UsageCall[], sessionId?: string): void;
  link(paneId: string, ids: readonly string[], sessionId?: string): void;
}

/** Bridge and tail reports into the usage store through the shared
 * verification — no live process asked for: usage describes the session and
 * account, which outlive the process, so a tail's final record after a crash
 * still counts. The pane's live state lands in the store; the calls it made
 * go to the usage ledger, and the stores it names to the tail. */
export function createUsageReportsLane(
  { usage, attribution, limits }: UsageLaneContext,
  routes: UsageReportRoutes,
): UsageLane {
  return createVerifiedPaneReports(attribution, {
    label: "usage report",
    subscribe: onUsageReport,
    apply: (paneId, payload) => {
      const carried = usage.report(paneId, payload);
      if (carried?.claim) limits.claim(carried.claim);
      if (carried?.calls?.length) routes.book(paneId, carried.calls, carried.sessionId);
      if (carried?.links?.length) routes.link(paneId, carried.links, carried.sessionId);
    },
  });
}
