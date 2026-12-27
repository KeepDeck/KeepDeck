import type { AgentStatusEvent, StatusNormalizer } from "@keepdeck/plugin-api";
import { reduceStatus, type PaneStatus } from "../domain/status";

/** Decode in file order, without committing either plugin state or activity.
 * Preview and delivery settlement use this same pure operation. */
export function normalizeStatusBatch(
  normalize: StatusNormalizer,
  payloads: readonly unknown[],
  at: number,
  initial: unknown,
  reply?: string,
  contextOnly = false,
  scope?: { conversation: string | null; previous: PaneStatus | null },
): { events: AgentStatusEvent[]; state: unknown; unmatched?: true } {
  let unmatched = false;
  let state = initial;
  const events: AgentStatusEvent[] = [];
  for (const payload of payloads) {
    const result = normalize(payload, at, { reply, state, conversation: scope?.conversation });
    if (!result) continue;
    const edges = result.kind === "status-reduction" ? result.events : [result];
    if (result.kind === "status-reduction" && result.diagnostic === "unmatched-failure") {
      unmatched = true;
      continue;
    }
    if (scope && edges.some((edge) => edge.kind === "turn-failed")) {
      // A file drain can open and close a request in the same batch. Check
      // its preceding facts before consuming the ending's decoder state.
      const current = events.reduce(reduceStatus, scope.previous)?.activity;
      if (!scope.conversation || !(current?.state === "working" || current?.state === "waiting" ||
        (current?.state === "failed" && current.error === "unknown"))) {
        unmatched = true;
        continue;
      }
    }
    if (result.kind === "status-reduction") state = result.state;
    if (!contextOnly) events.push(...edges);
  }
  return unmatched ? { events, state, unmatched } : { events, state };
}
