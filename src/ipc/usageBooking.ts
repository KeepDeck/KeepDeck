import { invoke } from "@tauri-apps/api/core";
import type { CallReport } from "./generated/usage/CallReport";
import type { KnownTeams } from "./generated/usage/KnownTeams";
import type { Place } from "./generated/usage/Place";
import type { UsageEndRead } from "./generated/usage/UsageEndRead";

/** The deck accepted `sessionId` for a pane of `agent`, `at` that instant. */
export async function usageBound(agent: string, sessionId: string, at: number): Promise<void> {
  await invoke("usage_bound", { agent, sessionId, at });
}

/** What the deck and its session journal knew of teams at this start: the
 * ledger takes over from it what old usage lacks. Once per start. */
export async function usageTeamsKnown(known: KnownTeams): Promise<void> {
  await invoke("usage_teams_known", { known });
}

/** Hand over calls the panes reported, in the order they came; the next only
 * once this has answered. What they add is told on the channel. */
export async function usageBookCalls(reports: readonly CallReport[]): Promise<void> {
  await invoke("usage_book_calls", { reports });
}

/** An agent reported at these times (unix ms), whether or not it used
 * anything. */
export async function usageReported(at: readonly number[]): Promise<void> {
  await invoke("usage_reported", { at });
}

/** From when (unix ms) this file of the session must be read again, asked by
 * a page that sees the session at `seen` and begins to follow the file for
 * the pane of `place`; null when the ledger cannot tell. */
export function usageSince(agent: string, sessionId: string, seen: number, place: Place, file: string): Promise<number | null> {
  return invoke<number | null>("usage_since", { agent, sessionId, seen, place, file });
}

/** What the end of a session's file has that `attempt` asked for. */
export async function usageEndAnswered(attempt: number, answer: UsageEndRead): Promise<void> {
  await invoke("usage_end_answered", { attempt, answer });
}
