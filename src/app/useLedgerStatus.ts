import { useSyncExternalStore } from "react";
import type { LedgerStatus } from "../ipc/generated/usage/LedgerStatus";
import { usageLedger } from "./usageFeed";

/** How the usage ledger stands; null until it said. */
export function useLedgerStatus(): LedgerStatus | null {
  return useSyncExternalStore(usageLedger.subscribe, usageLedger.status);
}
