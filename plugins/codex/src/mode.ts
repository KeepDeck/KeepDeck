/**
 * The mode codex really runs in, from the settings its rollout records: a
 * turn's own (`turn_context`), and those a change applies to the turns after
 * it (`thread_settings_applied`), written at once and so also between turns.
 *
 * `turn_context` holds the approval policy and sandbox, which codex writes as
 * the turn starts, AFTER any managed requirement had its say. A forbidden
 * `--dangerously-bypass-approvals-and-sandbox` falls back to the first
 * allowed value (a startup warning in the TUI), and what this record carries
 * is that fallback, not the flag (task-577, read in codex's config at
 * 67f0994b).
 *
 * Not from the hook payloads' `permission_mode`: codex builds it from the
 * approval policy alone, so it can show a turn is not YOLO but never that it
 * is — a turn that never asks inside a sandbox reads as bypass there.
 */
import { asNonEmptyString, isJsonRecord, parseInstant, type AgentPermissionMode, type AgentStatusEvent, type TailWatch } from "@keepdeck/plugin-api";

/** The fields a watch carries, by their dotted names. */
type CarriedSettings = Readonly<{ [key: string]: unknown }>;

/**
 * The settings codex applied to a thread — a `/permissions` choice among
 * them. No `replayContext`: an old record then reaches the deck only as a
 * reconcile, which publishes no mode.
 */
export const threadSettingsWatch: TailWatch = {
  match: [
    { key: "type", equals: "event_msg" },
    { key: "payload.type", equals: "thread_settings_applied" },
  ],
  keep: [
    "timestamp",
    "payload.type",
    "payload.thread_id",
    "payload.thread_settings.approval_policy",
    "payload.thread_settings.permission_profile.type",
  ],
  lane: "status",
};

/**
 * codex's approval policy and sandbox → the host's mode. YOLO is BOTH halves:
 * never asking, and no sandbox (`danger-full-access`, or the newer profile
 * model's `disabled`). Never asking inside a sandbox is codex deciding on its
 * own what it may do — `auto`. Any approval that asks is `ask`, the
 * `granular` object that picks what to ask about included. An approval
 * this dialect does not know, or a never-asking turn whose sandbox it cannot
 * read, says nothing.
 */
export function codexPermissionMode(
  approval: unknown,
  sandbox: unknown,
  profile: unknown,
): AgentPermissionMode | null {
  if (isJsonRecord(approval) && isJsonRecord(approval.granular)) return "ask";
  switch (approval) {
    case "untrusted":
    case "on-failure":
    case "on-request":
      return "ask";
    case "never": {
      // The profile is the newer model, and where it is written it decides
      // the sandbox half: the older field never overrules it toward YOLO.
      const unsandboxed = asNonEmptyString(profile) ? profile === "disabled" : sandbox === "danger-full-access";
      if (unsandboxed) return "yolo";
      return asNonEmptyString(sandbox) || asNonEmptyString(profile) ? "auto" : null;
    }
    default:
      return null;
  }
}

/** The mode one carried record says codex runs in, at the record's own time.
 * Anything else carried says nothing about the mode.
 *
 * Applied settings name their thread, and count only for `conversation`, the
 * one the pane is bound to: a forked history keeps its ancestors' records. */
export function codexModeEdge(record: CarriedSettings, conversation?: string | null): AgentStatusEvent | null {
  const at = parseInstant(record.timestamp);
  if (at === null) return null;
  const mode = recordedMode(record, conversation);
  return mode ? { kind: "permission-mode", at, mode } : null;
}

function recordedMode(record: CarriedSettings, conversation?: string | null): AgentPermissionMode | null {
  if (record.type === "turn_context") {
    return codexPermissionMode(
      record["payload.approval_policy"],
      record["payload.sandbox_policy.type"],
      record["payload.permission_profile.type"],
    );
  }
  if (record["payload.type"] !== "thread_settings_applied") return null;
  const thread = asNonEmptyString(record["payload.thread_id"]);
  if (!thread || thread !== conversation) return null;
  // This record has no legacy sandbox field.
  return codexPermissionMode(
    record["payload.thread_settings.approval_policy"],
    undefined,
    record["payload.thread_settings.permission_profile.type"],
  );
}
