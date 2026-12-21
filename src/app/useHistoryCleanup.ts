import { useSyncExternalStore } from "react";
import {
  clearHistory,
  getHistoryCleanupState,
  retryHistoryRemovals,
  subscribeHistoryCleanup,
  type HistoryCleanupState,
} from "./historyCleanupManager";

export type { HistoryCleanupState } from "./historyCleanupManager";

/** The live history cleanup — a React bridge over the
 * `historyCleanupManager` singleton. */
export function useHistoryCleanup(): HistoryCleanupState {
  return useSyncExternalStore(subscribeHistoryCleanup, getHistoryCleanupState);
}

/** What a view can do about the history: clear it — once the person
 * confirmed — or only retry the failed removals. */
export interface HistoryCleanupActions {
  clear(): Promise<void>;
  retry(): Promise<void>;
}

const actions: HistoryCleanupActions = {
  clear: () => clearHistory(),
  retry: () => retryHistoryRemovals(),
};

/** The cleanup port. Stable across renders. */
export function useHistoryCleanupActions(): HistoryCleanupActions {
  return actions;
}
