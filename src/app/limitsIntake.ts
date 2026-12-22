import { errorMessage, type NormalizedUsage } from "@keepdeck/plugin-api";
import type { LimitsClaim } from "../ipc/generated/limits/LimitsClaim";
import type { limitsClaim, limitsPaneAnew } from "../ipc/limits";
import { log } from "../ipc/log";

/** What the panes' sessions say of their agents' limits, on its way to where
 * the limits are kept. What counts is decided there. */
export interface LimitsIntake {
  claim(claim: LimitsClaim): void;
  /** The pane has a new session, its process ended, or it was closed. */
  anew(paneId: string): void;
}

export function createLimitsIntake(doors: { claim: typeof limitsClaim; anew: typeof limitsPaneAnew }): LimitsIntake {
  const tell = (what: string, sent: Promise<void>): void => {
    void sent.catch((error: unknown) => log.warn("web:limits", `${what} did not reach the limits: ${errorMessage(error)}`));
  };
  return {
    claim: (claim) => tell(`what a session of ${claim.agent} said`, doors.claim(claim)),
    anew: (paneId) => tell(`that ${paneId} starts over`, doors.anew(paneId)),
  };
}

/** What a session's report says of its agent's limits, or null for nothing:
 * its counters alone are something, for an agent whose claims count only
 * once those have moved. */
export function claimOf(
  { account, accountActivity }: Pick<NormalizedUsage, "account" | "accountActivity">,
  from: Pick<LimitsClaim, "agent" | "pane" | "replay" | "takenAt">,
): LimitsClaim | null {
  if (!account && !accountActivity) return null;
  return { ...from, account, witness: witnessOf(accountActivity) };
}

function witnessOf(activity: NormalizedUsage["accountActivity"]): LimitsClaim["witness"] {
  if (activity === undefined) return { kind: "notNeeded" };
  if (activity === null) return { kind: "missing" };
  return { kind: "seen", session: activity.sessionId, costUsd: activity.costUsd, apiMs: activity.apiDurationMs };
}
