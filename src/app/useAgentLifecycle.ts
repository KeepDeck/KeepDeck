import { useSyncExternalStore } from "react";
import type { AgentLifecycle } from "../domain/deck";
import { useRuntimePart } from "./runtimeContext";

/** Whether a pane's agent would read something sent to it now, as the
 * lifecycle machine says it; null for a pane it does not show, and for
 * none. */
export function useAgentLifecycle(paneId: string | null): AgentLifecycle | null {
  const orchestrator = useRuntimePart("orchestrator");
  return useSyncExternalStore(orchestrator.subscribe, () => (paneId === null ? null : orchestrator.reachOf(paneId)));
}
