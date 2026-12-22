import { isJsonRecord, type PaneUsage } from "@keepdeck/plugin-api";

/**
 * What one live session's reports amount to: context, tokens, cost. Partial
 * reports complete each other ([`mergePaneUsage`]), and none of it is kept —
 * a session dies with its pane. The TYPES and the per-agent normalizers live
 * with their owners: shapes in `@keepdeck/plugin-api` (`context/usage.ts`),
 * normalizers in each CLI plugin. How an account's limits stand is not
 * decided here, nor anywhere on the page: the app tells it
 * (`src/ipc/limits.ts`).
 */

export type { NormalizedUsage, PaneUsage, UsageNormalizer } from "@keepdeck/plugin-api";

/** Merge a pane's usage across partial reports: kimi delivers its window
 * size (`llm.request`) and its occupancy (`usage.record`) as separate events
 * — neither may erase the other. Incoming fields win, the context bag merges
 * field-wise. A different agent or an explicitly different session replaces
 * wholesale; a lower sequence in the same session is an out-of-order
 * delivery and is ignored. Relies on builders OMITTING absent fields rather
 * than setting them undefined. */
export function mergePaneUsage(
  current: PaneUsage | undefined,
  incoming: PaneUsage,
): PaneUsage {
  if (!current || current.agent !== incoming.agent) return incoming;
  if (
    incoming.sessionId !== undefined &&
    current.sessionId !== incoming.sessionId
  ) {
    return incoming;
  }
  if (
    incoming.sequence !== undefined &&
    current.sequence !== undefined &&
    incoming.sequence < current.sequence
  ) {
    return current;
  }
  return mergePaneFields(current, incoming);
}

/** Whether two readings of a pane say the same thing, field by field. A
 * report that only restates what the pane already holds changes nothing,
 * and nothing downstream — the chips — should hear of it. An absent field
 * and one set to undefined are the same absence. */
export function samePaneUsage(left: PaneUsage, right: PaneUsage): boolean {
  return sameValue(left, right);
}

function sameValue(left: unknown, right: unknown): boolean {
  if (left === right) return true;
  if (!isJsonRecord(left) || !isJsonRecord(right)) return false;
  const keys = new Set([...Object.keys(left), ...Object.keys(right)]);
  for (const key of keys) {
    if (!sameValue(left[key], right[key])) return false;
  }
  return true;
}

/** Fill gaps from a replay without allowing stale disk state to overwrite a
 * live report. This is the same field-wise merge rule with the precedence
 * reversed; unlike live delivery, a replay from another agent is ignored. */
export function mergePaneReplay(
  current: PaneUsage,
  replay: PaneUsage,
): PaneUsage {
  if (current.agent !== replay.agent) return current;
  return mergePaneFields(replay, current);
}

function mergePaneFields(base: PaneUsage, overlay: PaneUsage): PaneUsage {
  const context =
    base.context || overlay.context
      ? { ...base.context, ...overlay.context }
      : undefined;
  // `reportedAt` travels with the payload it describes, like every other
  // field. It is tempting to take the max — an out-of-order delivery (Claude's
  // arm-time drain pushes the root transcript before each subagent's, and a
  // dialect's catch-up order is a fixed list of KINDS rather than a timestamp
  // sort) does walk it backwards. But this field answers WHEN THIS
  // OBSERVATION HAPPENED, not how fresh the pane is. A max would stamp a
  // stale payload with a fresh instant, and would let a replay win the one
  // field `mergePaneReplay` exists to keep it from winning. The reader that
  // genuinely wants "newest" is the activity witness, and it takes its own
  // max over every report it sees.
  return { ...base, ...overlay, ...(context ? { context } : {}) };
}

/** The percentage a context bag amounts to, however it was reported. */
export function contextPct(
  context: PaneUsage["context"],
): number | undefined {
  if (!context) return undefined;
  if (context.usedPct !== undefined) return context.usedPct;
  if (
    context.usedTokens !== undefined &&
    context.windowTokens !== undefined &&
    context.windowTokens > 0
  ) {
    return Math.min(
      100,
      Math.max(0, (context.usedTokens / context.windowTokens) * 100),
    );
  }
  return undefined;
}
