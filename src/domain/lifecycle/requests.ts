/**
 * What the page reads of a dialog request and of the lifecycle's claims,
 * once for every door: the agent the person shaped (an [`AgentDraft`]) and
 * the teams in a folder.
 */
import type { AgentDialogResult } from "../agents";
import type { AgentDraft } from "./drafts";
import type { Claim } from ".";

/** The teams the machine's claims on a folder name — who works there. */
export function claimingTeams(claims: readonly Claim[]): string[] {
  return claims.flatMap((claim) => (claim.kind === "team" ? [claim.team] : []));
}

/** The fresh agent one dialog request describes, as it says it — a remote
 * agent with its endpoint. What is written of it, trimmed and sparse, is
 * `memberDraft`'s, the one every member passes. */
export function agentDraftFromRequest(agentType: string, request: AgentDialogResult): AgentDraft {
  return {
    agentType,
    name: request.name,
    yolo: request.yolo,
    ...(request.modelChoice && { modelChoice: request.modelChoice }),
    ...(request.remoteEndpoint && { location: { kind: "remote", endpoint: request.remoteEndpoint } }),
  };
}
