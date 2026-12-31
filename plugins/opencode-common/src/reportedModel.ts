import { asNonEmptyString, isJsonRecord, type AgentModel } from "@keepdeck/plugin-api";
import { rowId } from "./models";

/** What a 2.x or Native conversation runs on, as its reporter sends it: the
 * session's own `{ providerID, id, variant }`. OpenCode calls the variant of a
 * model with none chosen "default", which is no effort. 1.x reports no model. */
export const opencodeModel: AgentModel = {
  normalize(report) {
    if (!isJsonRecord(report) || !isJsonRecord(report.model)) return null;
    const sessionId = asNonEmptyString(report.sessionId);
    const provider = asNonEmptyString(report.model.providerID);
    const id = asNonEmptyString(report.model.id);
    if (!sessionId || !provider || !id) return null;
    const variant = asNonEmptyString(report.model.variant);
    const effort = variant === "default" ? undefined : variant;
    return { sessionId, choice: { id: rowId(provider, id), ...(effort && { effort }) } };
  },
};
