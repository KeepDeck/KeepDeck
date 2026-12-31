import { useCallback, useSyncExternalStore } from "react";
import type { PaneActivity } from "../domain/status";
import { useRuntimePart } from "./runtimeContext";

/**
 * The live activity of ONE pane's agent — or undefined when it has reported
 * no turn edge yet, and for no pane. A task without a holder listens to
 * nothing until it gets a pane.
 */
export function usePaneActivity(paneId: string | null): PaneActivity | undefined {
  const statusTracker = useRuntimePart("statusTracker");
  const subscribe = useCallback((listener: () => void) => {
    if (paneId === null) return () => {};
    return statusTracker.subscribePane(paneId, "activity", listener);
  }, [statusTracker, paneId]);
  return useSyncExternalStore(subscribe, () =>
    paneId === null ? undefined : statusTracker.getSnapshot().panes.get(paneId),
  );
}
