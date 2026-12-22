import { useSyncExternalStore } from "react";
import type { AgentReach } from "../domain/deck";
import { useRuntimePart } from "./runtimeContext";

/** Whether a pane's agent would read something sent to it now, as the
 * lifecycle machine says it; null for a pane it does not show, and for
 * none. */
export function useAgentReach(paneId: string | null): AgentReach | null {
  const orchestrator = useRuntimePart("orchestrator");
  return useSyncExternalStore(orchestrator.subscribe, () => (paneId === null ? null : orchestrator.reachOf(paneId)));
}
