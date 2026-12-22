import { Channel, invoke } from "@tauri-apps/api/core";
import type { AccountReport } from "./generated/limits/AccountReport";
import type { LimitsClaim } from "./generated/limits/LimitsClaim";
import type { LimitsPeaks } from "./generated/limits/LimitsPeaks";
import type { LimitsTold } from "./generated/limits/LimitsTold";

/** The providers' limits, on one channel from now: how they stand, and what
 * the page is asked for. Once per page life, and before the page tells of its
 * sources, of who runs and of being hidden: what was told before is
 * forgotten. */
export async function limitsSubscribe(onTold: (told: LimitsTold) => void): Promise<void> {
  const channel = new Channel<LimitsTold>();
  channel.onmessage = onTold;
  await invoke("limits_subscribe", { onLimits: channel });
}

/** The agent has a source of its limits, a first one or another; or none any
 * more. */
export async function limitsSource(agent: string, declared: boolean): Promise<void> {
  await invoke("limits_source", { agent, declared });
}

/** The agent's first process started, or its last one ended. */
export async function limitsAgentRuns(agent: string, runs: boolean): Promise<void> {
  await invoke("limits_agent_runs", { agent, runs });
}

export async function limitsPageHidden(hidden: boolean): Promise<void> {
  await invoke("limits_page_hidden", { hidden });
}

/** What a session said of its agent's account. */
export async function limitsClaim(claim: LimitsClaim): Promise<void> {
  await invoke("limits_claim", { claim });
}

/** The pane has a new session, its process ended, or it was closed. */
export async function limitsPaneAnew(pane: string): Promise<void> {
  await invoke("limits_pane_anew", { pane });
}

/** The read asked for by `attempt` ended: with an account, or without. */
export async function limitsReadEnded(attempt: number, account: AccountReport | null): Promise<void> {
  await invoke("limits_read_ended", { attempt, account });
}

/** Whether anything took the notice asked for by `attempt`. */
export async function limitsAnnounced(attempt: number, shown: boolean): Promise<void> {
  await invoke("limits_announced", { attempt, shown });
}

/** Every window's highest reading over the days `from` to `to` of the
 * reader's calendar, named as "2026-12-22" and both included; null for what
 * names no day. */
export function limitsPeaks(from: string, to: string): Promise<LimitsPeaks | null> {
  return invoke<LimitsPeaks | null>("limits_peaks", { from, to });
}
