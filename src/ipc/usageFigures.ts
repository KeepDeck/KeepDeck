import { invoke } from "@tauri-apps/api/core";
import type { UsageQuestion } from "./generated/usage/UsageQuestion";
import type { UsageReply } from "./generated/usage/UsageReply";

/** The figures asked for, all from one state of the ledger; null while it is
 * not loaded. */
export function usageAsk(questions: readonly UsageQuestion[]): Promise<UsageReply | null> {
  return invoke<UsageReply | null>("usage_ask", { questions });
}
