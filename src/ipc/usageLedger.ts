import { Channel, invoke } from "@tauri-apps/api/core";
import type { UsageRow } from "../domain/usage/history/event";
import type { CallReport } from "./generated/usage/CallReport";
import type { KnownTeams } from "./generated/usage/KnownTeams";
import type { LedgerChange } from "./generated/usage/LedgerChange";
import type { LedgerTold } from "./generated/usage/LedgerTold";
import type { UsageBackup } from "./generated/usage/UsageBackup";
import type { UsageQuestion } from "./generated/usage/UsageQuestion";
import type { UsageReply } from "./generated/usage/UsageReply";

/** What the ledger tells: how it stands, and what of its rows changed. */
export type UsageLedgerTold = Omit<LedgerTold, "change"> & { change: RowsRead<LedgerChange> | null };

/** The rows as the page reads them: priced, or said to be unpriced. */
type RowsRead<C> = C extends { rows: unknown } ? Omit<C, "rows"> & { rows: UsageRow[] } : never;

/** The usage ledger, on one channel from now: all of it once it is loaded,
 * then every change, in the order it was told. Once per page life. */
export async function usageSubscribe(onTold: (told: UsageLedgerTold) => void): Promise<void> {
  const channel = new Channel<UsageLedgerTold>();
  channel.onmessage = onTold;
  await invoke("usage_subscribe", { onLedger: channel });
}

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

/** From when (unix ms) a followed file of this session must be read again,
 * asked by a page that sees the session at `seen`; null when the ledger
 * cannot tell. */
export function usageSince(agent: string, sessionId: string, seen: number): Promise<number | null> {
  return invoke<number | null>("usage_since", { agent, sessionId, seen });
}

/** The figures asked for, all from one state of the ledger; null while it is
 * not loaded. */
export function usageAsk(questions: readonly UsageQuestion[]): Promise<UsageReply | null> {
  return invoke<UsageReply | null>("usage_ask", { questions });
}

/** The copies the history can go back to, each with the command that does it. */
export async function usageBackups(): Promise<UsageBackup[]> {
  return await invoke<UsageBackup[]>("usage_backups");
}
