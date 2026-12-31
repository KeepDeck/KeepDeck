import type { AgentStatusEvent, ProgramStatus, StatusNormalizer, StatusObservation, StatusReceipt } from "@keepdeck/plugin-api";
import { isCalm, reduceStatus, type PaneStatus } from "../domain/status";

/** Decode in file order, without committing either plugin state or activity.
 * Preview and delivery settlement use this same pure operation. */
export function normalizeStatusBatch(
  normalize: StatusNormalizer,
  payloads: readonly unknown[],
  at: number,
  initial: unknown,
  reply?: string,
  contextOnly = false,
  scope?: { conversation: string | null; previous: PaneStatus | null; reconcile: boolean },
  observation?: StatusObservation,
): { events: AgentStatusEvent[]; receipt?: StatusReceipt; retract?: ProgramStatus; dismiss?: ProgramStatus; state: unknown; unmatched?: true; confirmed?: unknown } {
  let receipt: StatusReceipt | undefined;
  let retract: ProgramStatus | undefined;
  let dismiss: ProgramStatus | undefined;
  let confirmed: unknown;
  let unmatched = false;
  let state = initial;
  const events: AgentStatusEvent[] = [];
  for (const payload of payloads) {
    const result = normalize(payload, at, { reply, state, conversation: scope?.conversation,
      observation: observation && { ...observation, checkpoint: receipt ? receipt.state : observation.checkpoint },
    });
    if (!result) continue;
    const edges = result.kind === "status-reduction" ? result.events : [result];
    if (result.kind === "status-reduction" && result.diagnostic === "unmatched-failure") {
      unmatched = true;
      continue;
    }
    if (scope) {
      const lower = scope.previous?.turnStartedAt;
      const started = edges.find((edge) => edge.kind === "turn-observed");
      // A late store prompt must not seed the decoder of a later request.
      if (started && lower !== undefined && started.at < lower) continue;
      if (scope.reconcile && scope.conversation && started && lower !== undefined &&
          result.kind === "status-reduction" && result.confirmTurn) {
        confirmed = result.confirmTurn(initial);
      }
      const failure = edges.find((edge) => edge.kind === "turn-failed");
      if (failure) {
        // A file drain can open and close a request in the same batch.
        // Ask the activity fold before consuming the ending's checkpoint.
        const current = events.reduce(reduceStatus, scope.previous);
        if (!scope.conversation || !current || isCalm(current.activity) ||
            reduceStatus(current, failure) === current) {
          unmatched = true;
          continue;
        }
      }
    }
    if (result.kind === "status-reduction") {
      if (result.retract && result.retract !== observation?.program) continue;
      state = result.state;
      receipt = result.receipt ?? receipt;
      retract = result.retract ?? retract;
      dismiss = result.dismiss ?? dismiss;
    }
    if (!contextOnly) events.push(...edges);
  }
  return { events, state, receipt, retract, dismiss, ...(unmatched ? { unmatched: true } : {}), ...(confirmed !== undefined ? { confirmed } : {}) };
}
