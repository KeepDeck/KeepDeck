/**
 * What one line of a claude transcript says about its pane, while the
 * transcript is still being written.
 *
 * Without a Mod the transcript confirms the end of a main turn. A Stop
 * hook runs before /goal decides whether to continue. Only turn_duration
 * follows the final decision, including when a goal is paused unmet.
 * A queued prompt can also follow an interrupt in the same read. Both
 * records must travel together so the old cancellation cannot end new work.
 *
 * This used to be the HOST's knowledge: it read `interruptedMessageId` out of
 * a claude record, decided the record meant an interrupt, minted a word for
 * it and routed on the word it had minted, while this plugin translated that
 * word back into the status union. What moved is the deciding.
 */
import {
  isJsonRecord,
  jsonl,
  parseInstant,
  type JsonlRequest,
  type SessionTailDialect,
} from "@keepdeck/plugin-api";

/** The fields of a transcript line this dialect reads. Everything else on a
 * line — the message, its content, its tool calls — is deliberately absent:
 * a shape with nowhere to put a conversation cannot leak one. */
interface ClaudeRecord {
  type?: unknown;
  /** The id of the assistant message the user cut short. STRUCTURED, and the
   * reason this is keyed on a field rather than on the "[Request
   * interrupted…]" text: an assistant merely quoting that phrase must not
   * end its own turn. */
  interruptedMessageId?: unknown;
  timestamp?: unknown;
  "origin.kind"?: unknown;
  promptSource?: unknown;
  isMeta?: unknown;
  isSidechain?: unknown;
  subtype?: unknown;
  "attachment.type"?: unknown;
  "attachment.met"?: unknown;
  "attachment.failed"?: unknown;
  uuid?: unknown;
  parentUuid?: unknown;
  hookCount?: unknown;
  hasOutput?: unknown;
  preventedContinuation?: unknown;
}

/** Claude 2.1.347 can cancel the evaluator after Stop without emitting
 * Interrupt or interruptedMessageId. A cancelled check links its summary
 * directly to the answer (or its prompt snapshot). A decided check links
 * through its verdict. Require that positive link even if a read lost rows.
 * The Mod gets an explicit aborted turn and never needs this inference. */
export interface GoalCheck {
  readonly at: number;
  readonly parent?: string;
}

export function readGoalCheck(
  record: ClaudeRecord,
  goal: GoalCheck | undefined,
  stopAt: number | undefined,
): GoalCheck | { interruptedAt: number } | undefined {
  const at = parseInstant(record.timestamp);
  if (at === null || record.isSidechain === true || (goal && at < goal.at)) return goal;
  if (record.type === "attachment" && record["attachment.type"] === "goal_status") {
    // Both the initial sentinel and an unmet verdict can precede a check.
    // Neither says the turn started or finished.
    return record["attachment.met"] === false && record["attachment.failed"] !== true ? { at } : undefined;
  }
  if (!goal) return undefined;
  if (record.type === "assistant" ||
    (record.type === "attachment" && record["attachment.type"] === "prompt_snapshot")) {
    return typeof record.uuid === "string" && record.uuid ? { at, parent: record.uuid } : { at };
  }
  if (record.type === "system" && record.subtype === "stop_hook_summary" &&
    stopAt !== undefined && goal.at <= stopAt && stopAt <= at &&
    goal.parent && record.parentUuid === goal.parent &&
    typeof record.hookCount === "number" && record.hookCount >= 2 &&
    record.hasOutput === false && record.preventedContinuation === false) {
    return { interruptedAt: at };
  }
  return goal;
}

/** Any JSON object: every field above is read as `unknown`. */
function isClaudeRecord(value: unknown): value is ClaudeRecord {
  return isJsonRecord(value);
}

/**
 * Line kinds claude writes that say nothing about the turn.
 *
 * Taken from twelve of the largest transcripts on a real machine, where they
 * account for every line that is not an interrupt marker. The list exists so
 * that a SIXTEENTH kind arriving is visible: today an unrecognised line is
 * indistinguishable from an ordinary one, and that is exactly how a format
 * that moved goes unnoticed until somebody reports a pane stuck on
 * "working". Naming what we skip is what makes the unnamed loud.
 *
 * `user` and `assistant` are in here too: an ordinary user line is one this
 * dialect looked at and had nothing to say about, which is different from
 * one it did not recognise.
 */
const ORDINARY = new Set([
  "assistant",
  "user",
  "attachment",
  "last-prompt",
  "mode",
  "permission-mode",
  "ai-title",
  "system",
  "queue-operation",
  "file-history-snapshot",
  "file-history-delta",
  "atis-latch",
  "agent-name",
  "bridge-session",
  "frame-link",
  "cost-state",
  "summary",
]);

export const claudeTail: SessionTailDialect<JsonlRequest, ClaudeRecord> = {
  format: jsonl(isClaudeRecord),

  /**
   * Lifecycle metadata only; prompt and assistant contents stay on disk.
   *
   * The reader applying this cannot tell an interrupt from a tool result: it
   * compares declared keys and copies selected metadata. What that buys is measured — a
   * claude transcript is mostly assistant records, which are the fat ones,
   * and a follower without this would carry a session's whole output to
   * somebody who wants a timestamp.
   *
   * `keep` names no message field, so a message cannot leave the transcript
   * through here. Not as a rule to remember — the field is simply never
   * copied.
   */
  watches: [{
    match: [{ key: "type", equals: "user" }, { key: "interruptedMessageId" }],
    keep: ["type", "interruptedMessageId", "timestamp", "isSidechain"],
    lane: "status",
  }, {
    match: [{ key: "type", equals: "user" }, { key: "origin.kind", equals: "human" }],
    keep: ["type", "timestamp", "origin.kind", "promptSource", "isMeta", "isSidechain"],
    lane: "status",
  }, {
    match: [{ key: "type", equals: "system" }, { key: "subtype", equals: "turn_duration" }],
    keep: ["type", "subtype", "timestamp", "isSidechain"],
    lane: "status",
  }, {
    match: [{ key: "type", equals: "attachment" }, { key: "attachment.type", equals: "goal_status" }],
    keep: ["type", "timestamp", "isSidechain", "attachment.type", "attachment.met", "attachment.failed"],
    lane: "status",
  }, {
    match: [{ key: "type", equals: "assistant" }, { key: "message.stop_reason", equals: "end_turn" }],
    keep: ["type", "timestamp", "isSidechain", "uuid"],
    lane: "status",
  }, {
    match: [{ key: "type", equals: "attachment" }, { key: "attachment.type", equals: "prompt_snapshot" }],
    keep: ["type", "timestamp", "isSidechain", "uuid", "attachment.type"],
    lane: "status",
  }, {
    match: [{ key: "type", equals: "system" }, { key: "subtype", equals: "stop_hook_summary" }],
    keep: ["type", "subtype", "timestamp", "isSidechain", "parentUuid", "hookCount", "hasOutput", "preventedContinuation"],
    lane: "status",
  }],

  /** claude's own reporter names the transcript it writes, so there is no
   * path to reconstruct here — no project slug, no directory rule. A pane
   * whose agent has not reported yet has no store to follow, and that is an
   * ordinary state: it arrives on a later look. */
  follow: async (pane) => (pane.store ? { path: pane.store } : null),

  read: (record) => {
    const at = parseInstant(record.timestamp);
    if (at === null || record.isSidechain === true) return null;
    if (record.type === "system" && record.subtype === "turn_duration") {
      return { kind: "turn-end", at };
    }
    if (record.type !== "user") return null;
    if (
      record["origin.kind"] === "human" && record.isMeta !== true &&
      (record.promptSource === "typed" || record.promptSource === "queued")
    ) return { kind: "turn-observed", at };
    const interrupted =
      typeof record.interruptedMessageId === "string" &&
      record.interruptedMessageId !== "";
    if (!interrupted) return null;
    // Unstamped is not reportable. The staleness guard compares this instant
    // against the turn it would end, so an interrupt with no honest time
    // cannot be placed — and placing it wrongly ends a turn that is running.
    return { kind: "interrupted", at, scope: "main" };
  },

  ignores: (record) =>
    typeof record.type === "string" && ORDINARY.has(record.type),
};
