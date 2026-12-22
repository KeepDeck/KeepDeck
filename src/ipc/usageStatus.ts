import { Channel, invoke } from "@tauri-apps/api/core";
import type { UsageBackup } from "./generated/usage/UsageBackup";
import type { UsageTold } from "./generated/usage/UsageTold";

/** What the user is to be told, each to be answered by its attempt whether it
 * was shown (`usageNotices`). */
export type UsageAsk = Exclude<UsageTold, { kind: "ledger" }>;

/** The usage ledger, on one channel from now: how it stands and which state
 * its figures are answered from, at once and whenever either changed, in the
 * order it was told, and between them what the user is to be told. Once per
 * page life. */
export async function usageSubscribe(onTold: (told: UsageTold) => void): Promise<void> {
  const channel = new Channel<UsageTold>();
  channel.onmessage = onTold;
  await invoke("usage_subscribe", { onUsage: channel });
}

/** The copies the history can go back to, each with the command that does it. */
export async function usageBackups(): Promise<UsageBackup[]> {
  return await invoke<UsageBackup[]>("usage_backups");
}
