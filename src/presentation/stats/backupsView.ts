import { shellLine } from "../../domain/mcp/shellLine";
import type { UsageBackup } from "../../ipc/generated/usage/UsageBackup";

export interface BackupsView {
  title: string;
  /** What to do with a command. */
  hint: string;
  copy: string;
  rows: { name: string; size: string; command: string }[];
}

/** The copies the usage history can go back to, or null for none. */
export function backupsView(backups: readonly UsageBackup[]): BackupsView | null {
  if (backups.length === 0) return null;
  return {
    title: `Backups of your usage history (${backups.length})`,
    hint: "To go back to one, quit KeepDeck, run its command in Terminal and open KeepDeck again. The history you have now is kept beside it.",
    copy: "Copy command",
    rows: backups.map(({ name, bytes, command: [program = "", ...args] }) => ({
      name,
      size: `${(bytes / 1e6).toFixed(1)} MB`,
      command: shellLine({ command: program, args }),
    })),
  };
}
