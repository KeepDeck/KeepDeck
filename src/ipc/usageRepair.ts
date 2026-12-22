import { invoke } from "@tauri-apps/api/core";
import type { UsageRepairOffer } from "./generated/usage/UsageRepairOffer";
import type { UsageRepairOutcome } from "./generated/usage/UsageRepairOutcome";
import type { UsageRepairPick } from "./generated/usage/UsageRepairPick";
import type { UsageSessionFile } from "./generated/usage/UsageSessionFile";
import type { UsageSessionFiles } from "./generated/usage/UsageSessionFiles";

/** The page can read the files of sessions now, and answers whenever it is
 * asked for some. */
export async function usagePageReads(): Promise<void> {
  await invoke("usage_page_reads");
}

/** What the files say of the session that `attempt` asked for; none where they
 * cannot be read. */
export async function usageFilesRead(attempt: number, files: readonly UsageSessionFile[]): Promise<void> {
  await invoke("usage_files_read", { attempt, files });
}

/** Take the lines out of the figures, a copy of the history first. `files`:
 * those of the sessions of the offered ones, read anew. */
export function repairApply(picks: readonly UsageRepairPick[], files: readonly UsageSessionFiles[]): Promise<UsageRepairOutcome> {
  return invoke<UsageRepairOutcome>("usage_repair_apply", { picks, files });
}

/** Leave the lines as they are for good. */
export function repairKeep(offers: readonly UsageRepairOffer[]): Promise<UsageRepairOutcome> {
  return invoke<UsageRepairOutcome>("usage_repair_keep", { offers });
}

/** Put back what the decisions of these numbers took out. */
export function repairUndo(ids: readonly number[]): Promise<UsageRepairOutcome> {
  return invoke<UsageRepairOutcome>("usage_repair_undo", { ids });
}
