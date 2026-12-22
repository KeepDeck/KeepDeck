import { shellLine } from "../../domain/mcp/shellLine";
import { formatLocalDay, formatStep } from "../../domain/usage/format";
import type { UsageBackup } from "../../ipc/generated/usage/UsageBackup";

export interface BackupsView {
  title: string;
  /** What to do with a command. */
  hint: string;
  copy: string;
  /** `from`: of when a copy is, by the reader's clock. */
  rows: { name: string; from: string; size: string; command: string }[];
}

/** The copies the usage history can go back to, or null for none. */
export function backupsView(backups: readonly UsageBackup[]): BackupsView | null {
  if (backups.length === 0) return null;
  return {
    title: `Backups of your usage history (${backups.length})`,
    hint: "To go back to one, quit KeepDeck, run its command in Terminal and open KeepDeck again. The history you have now is kept beside it.",
    copy: "Copy command",
    rows: backups.map(({ name, bytes, at, command: [program = "", ...args] }) => ({
      name,
      from: `${formatLocalDay(at, true)}, ${formatStep(at, "hour")}`,
      size: `${(bytes / 1e6).toFixed(1)} MB`,
      command: shellLine({ command: program, args }),
    })),
  };
}
