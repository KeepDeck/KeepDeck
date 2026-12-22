import type { LedgerStatus } from "../../ipc/generated/usage/LedgerStatus";

/** How a loaded ledger with nothing to report stands, but for `over`. */
export function statusOf(over: Partial<LedgerStatus> = {}): LedgerStatus {
  return { loading: false, trouble: null, limited: null, delayed: 0, heldBack: 0, files: { awards: null, digest: null, activity: null }, ...over };
}
