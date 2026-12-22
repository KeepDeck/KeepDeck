import { useSyncExternalStore } from "react";
import type { LedgerStatus } from "../ipc/generated/usage/LedgerStatus";
import { getUsageHistorySnapshot, subscribeUsageHistory } from "./usageHistoryManager";

const status = () => getUsageHistorySnapshot().status;

/** How the usage ledger stands, for a surface that reads none of its rows;
 * null until it said. */
export function useLedgerStatus(): LedgerStatus | null {
  return useSyncExternalStore(subscribeUsageHistory, status);
}
