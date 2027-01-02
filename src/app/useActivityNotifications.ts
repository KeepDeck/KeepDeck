import { useEffect, useRef } from "react";
import type { AgentInfo } from "../domain/agents";
import type { Project } from "../domain/deck";
import { initActivityNotifications } from "./notificationProducers";
import { useRuntimePart } from "./runtimeContext";

/**
 * Mount the activity → notification producer. One subscription per app; the
 * deck facts a message needs (names change and panes close while the
 * subscription lives) are read through a ref at announce time, so the
 * composition root stays one line — the producer's internals are this
 * feature's, not the root's.
 */
export function useActivityNotifications(
  projects: Project[],
  agents: AgentInfo[],
): void {
  const statusTracker = useRuntimePart("statusTracker");
  const facts = useRef({ projects, agents });
  facts.current = { projects, agents };
  useEffect(
    () => initActivityNotifications(statusTracker, () => facts.current),
    [statusTracker],
  );
}
