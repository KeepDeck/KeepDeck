import { asNonEmptyString, isJsonRecord, type AgentModel } from "@keepdeck/plugin-api";

/** What the conversation runs on, as the statusLine names it: by claude's
 * own ids, and right after a `/model` or `/effort` with no turn made. A
 * model without levels has no `effort`. */
export const claudeModel: AgentModel = {
  normalize(report) {
    const line = isJsonRecord(report) ? report.statusline : undefined;
    if (!isJsonRecord(line)) return null;
    const sessionId = asNonEmptyString(line.session_id);
    const id = isJsonRecord(line.model) ? asNonEmptyString(line.model.id) : undefined;
    const effort = isJsonRecord(line.effort) ? asNonEmptyString(line.effort.level) : undefined;
    return sessionId && id ? { sessionId, choice: { id, ...(effort && { effort }) } } : null;
  },
};
