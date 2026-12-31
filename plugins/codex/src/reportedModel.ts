import { asNonEmptyString, isJsonRecord, type AgentModel } from "@keepdeck/plugin-api";

/** What the conversation runs on, as codex's server names it: when it opens
 * the conversation, and at once after each change with no turn made. The
 * native half of this plugin passes both on in one shape
 * (`native/subscription.rs`). In plan mode the effort is the plan's own. */
export const codexModel: AgentModel = {
  normalize(report) {
    if (!isJsonRecord(report)) return null;
    const sessionId = asNonEmptyString(report.threadId);
    const id = asNonEmptyString(report.model);
    const effort = asNonEmptyString(report.effort);
    return sessionId && id ? { sessionId, choice: { id, ...(effort && { effort }) } } : null;
  },
};
