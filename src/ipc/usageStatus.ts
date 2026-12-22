import { Channel, invoke } from "@tauri-apps/api/core";
import type { UsageBackup } from "./generated/usage/UsageBackup";
import type { UsageTold } from "./generated/usage/UsageTold";

/** What the page is asked for, each to be answered by its attempt: to tell the
 * user something (`usageNotices`), or to read the files of a session
 * (`usageReadings`). */
export type UsageAsk = Exclude<UsageTold, { kind: "ledger" | "repairs" }>;

/** The usage ledger, on one channel from now: how it stands, which state its
 * figures are answered from and what was counted twice, at once and whenever
 * one of them changed, in the order it was told, and between them what the
 * page is asked for. Once per page life. */
export async function usageSubscribe(onTold: (told: UsageTold) => void): Promise<void> {
  const channel = new Channel<UsageTold>();
  channel.onmessage = onTold;
  await invoke("usage_subscribe", { onUsage: channel });
}

/** The copies the history can go back to, each with the command that does it. */
export async function usageBackups(): Promise<UsageBackup[]> {
  return await invoke<UsageBackup[]>("usage_backups");
}
