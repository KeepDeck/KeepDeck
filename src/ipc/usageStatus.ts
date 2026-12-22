import { Channel, invoke } from "@tauri-apps/api/core";
import type { UsageRow } from "../domain/usage/history/event";
import type { LedgerChange } from "./generated/usage/LedgerChange";
import type { LedgerTold } from "./generated/usage/LedgerTold";
import type { UsageBackup } from "./generated/usage/UsageBackup";
import type { UsageTold } from "./generated/usage/UsageTold";

/** What the ledger tells: how it stands, and what of its rows changed. */
export type UsageLedgerTold = { kind: "ledger" } & Omit<LedgerTold, "change"> & { change: RowsRead<LedgerChange> | null };

/** What the user is to be told, each to be answered by its attempt whether it
 * was shown (`usageNotices`). */
export type UsageAsk = Exclude<UsageTold, { kind: "ledger" }>;

/** The rows as the page reads them: priced, or said to be unpriced. */
type RowsRead<C> = C extends { rows: unknown } ? Omit<C, "rows"> & { rows: UsageRow[] } : never;

/** The usage ledger, on one channel from now: all of it once it is loaded,
 * then every change, in the order it was told, and between them what the user
 * is to be told. Once per page life. */
export async function usageSubscribe(onTold: (told: UsageLedgerTold | UsageAsk) => void): Promise<void> {
  const channel = new Channel<UsageLedgerTold | UsageAsk>();
  channel.onmessage = onTold;
  await invoke("usage_subscribe", { onUsage: channel });
}

/** The copies the history can go back to, each with the command that does it. */
export async function usageBackups(): Promise<UsageBackup[]> {
  return await invoke<UsageBackup[]>("usage_backups");
}
