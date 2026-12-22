import { shellLine } from "../../domain/mcp/shellLine";
import { formatLocalDay, formatStep } from "../format";
import type { LedgerStatus } from "../../ipc/generated/usage/LedgerStatus";
import type { UsageBackup } from "../../ipc/generated/usage/UsageBackup";
import type { UsageBackupKind } from "../../ipc/generated/usage/UsageBackupKind";

export interface BackupsView {
  title: string;
  /** What to do with a command. */
  hint: string;
  copy: string;
  /** `kind`: how a copy came to be, null where that is not known; `from`: of
   * when it is, by the reader's clock. */
  rows: { name: string; kind: string | null; from: string; size: string; command: string }[];
}

function kindWords(kind: UsageBackupKind): string {
  switch (kind) {
    case "beforeUpdate":
      return "before an update";
    case "beforeRepair":
      return "before a repair";
    case "replacedByRestore":
      return "replaced by a restore";
  }
}

/** The copies the usage history can go back to: only while something is wrong
 * with it, for nobody looks for them otherwise. Null for none to show. */
export function backupsView(backups: readonly UsageBackup[], status: LedgerStatus | null): BackupsView | null {
  if (backups.length === 0 || status === null || status.trouble === null) return null;
  return {
    title: `Backups of your usage history (${backups.length})`,
    hint: "To go back to one, quit KeepDeck, run its command in Terminal and open KeepDeck again. The history you have now is kept beside it.",
    copy: "Copy command",
    rows: backups.map(({ name, bytes, at, kind, command: [program = "", ...args] }) => ({
      name,
      kind: kind && kindWords(kind),
      from: `${formatLocalDay(at, true)}, ${formatStep(at, "hour")}`,
      size: `${(bytes / 1e6).toFixed(1)} MB`,
      command: shellLine({ command: program, args }),
    })),
  };
}
