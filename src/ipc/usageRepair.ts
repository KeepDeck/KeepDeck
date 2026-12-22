import { invoke } from "@tauri-apps/api/core";
import type { UsageRepairOffer } from "./generated/usage/UsageRepairOffer";
import type { UsageRepairOutcome } from "./generated/usage/UsageRepairOutcome";
import type { UsageRepairPick } from "./generated/usage/UsageRepairPick";
import type { UsageRepairs } from "./generated/usage/UsageRepairs";
import type { UsageSession } from "./generated/usage/UsageSession";
import type { UsageSessionFile } from "./generated/usage/UsageSessionFile";
import type { UsageSessionFiles } from "./generated/usage/UsageSessionFiles";

/** What an older build counted twice, as far as it is known, and what was
 * decided of it; null while the ledger is not loaded. */
export function usageRepairs(): Promise<UsageRepairs | null> {
  return invoke<UsageRepairs | null>("usage_repairs");
}

/** The sessions whose files are to be looked through for it; null while the
 * ledger cannot tell. */
export function repairSuspects(): Promise<UsageSession[] | null> {
  return invoke<UsageSession[] | null>("usage_repair_suspects");
}

/** What the files of one of them say; answers once it was looked through, with
 * false where the ledger could not do that now. */
export function repairCheck(session: UsageSession, files: readonly UsageSessionFile[]): Promise<boolean> {
  return invoke<boolean>("usage_repair_check", { session, files });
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
