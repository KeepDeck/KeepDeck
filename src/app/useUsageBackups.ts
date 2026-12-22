import { errorMessage } from "@keepdeck/plugin-api";
import { useEffect, useState } from "react";
import type { LedgerStatus } from "../ipc/generated/usage/LedgerStatus";
import type { UsageBackup } from "../ipc/generated/usage/UsageBackup";
import { log } from "../ipc/log";
import { usageBackups } from "../ipc/usageStatus";

const NONE: readonly UsageBackup[] = [];

/** The copies the usage history can go back to: read once a view of it opens,
 * and again when the ledger comes to stand another way or `made`, the copy
 * made last, is another. */
export function useUsageBackups(status: LedgerStatus | null, made: string | null): readonly UsageBackup[] {
  const [backups, setBackups] = useState(NONE);
  const loading = status?.loading;
  const trouble = status?.trouble?.code;
  useEffect(() => {
    let current = true;
    usageBackups().then(
      (read) => {
        if (current) setBackups(read);
      },
      (error: unknown) => log.warn("web:usage", `the backups of the usage history cannot be listed: ${errorMessage(error)}`),
    );
    return () => {
      current = false;
    };
  }, [loading, trouble, made]);
  return backups;
}
