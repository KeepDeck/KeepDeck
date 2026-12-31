import { isJsonRecord, type AgentModel, type UsageCall } from "@keepdeck/plugin-api";
import { onAgentReport } from "../ipc/agentReport";
import type { BridgeReport } from "../ipc/bridgeReport";
import type { PaneModels } from "./paneModels";
import type { UsageLane, UsageLaneContext } from "./usageChannelSource";
import { createVerifiedPaneReports } from "./verifiedPaneReports";

/** Where a verified report's calls and named stores go. */
export interface AgentReportRoutes {
  measured?(pane: string, terminal: number, conversation: string, tokens: number): void;
  restored(receive: (report: BridgeReport) => void): void;
  book(paneId: string, calls: readonly UsageCall[], sessionId?: string): void;
  link(paneId: string, ids: readonly string[], sessionId?: string): void;
  /** The agent's own reading of what a conversation runs on. */
  modelOf(agentId: string): AgentModel | undefined;
  /** An agent reported at this time, whether or not it used anything. */
  heard(at: number): void;
}

/** Bridge and tail reports into the usage store through the shared
 * verification — no live process asked for: usage describes the session and
 * account, which outlive the process, so a tail's final record after a crash
 * still counts. The pane's live state lands in the store; the calls it made
 * go to the usage ledger, the stores it names to the tail, and its time to
 * where the days with a report are kept.
 *
 * What the conversation runs on is read from the same reports, apart from
 * usage: either may find nothing in a report the other reads. */
export function createAgentReportsLane(
  { usage, attribution, limits }: UsageLaneContext,
  models: Pick<PaneModels, "report">,
  routes: AgentReportRoutes,
): UsageLane {
  return createVerifiedPaneReports(attribution, {
    label: "agent report",
    subscribe: (handler) => onAgentReport(handler, () => routes.restored(handler)),
    apply: (paneId, payload, { terminalId }) => {
      // A subagent's reading, marked by the host's tailer, is of its own
      // context and model: the role stands in the main conversation's.
      const ofSubagent = isJsonRecord(payload) && payload.subagent === true;
      // A replay tells of the past.
      if (terminalId !== undefined && !ofSubagent && isJsonRecord(payload) && payload.catchUp !== true && typeof payload.agent === "string") {
        const said = routes.modelOf(payload.agent)?.normalize(payload);
        if (said) models.report(paneId, terminalId, said.sessionId, { choice: said.choice, observedAt: new Date().toISOString() });
      }
      const carried = usage.report(paneId, payload);
      if (!ofSubagent && terminalId !== undefined && carried?.sessionId && carried.usedTokens !== undefined) {
        routes.measured?.(paneId, terminalId, carried.sessionId, carried.usedTokens);
      }
      if (carried?.claim) limits.claim(carried.claim);
      if (carried?.reportedAt !== undefined) routes.heard(carried.reportedAt);
      if (carried?.calls?.length) routes.book(paneId, carried.calls, carried.sessionId);
      if (carried?.links?.length) routes.link(paneId, carried.links, carried.sessionId);
    },
  });
}
