import {
  asNonEmptyString,
  carriedRecord,
  isJsonRecord,
  type AgentModel,
  type TailWatch,
} from "@keepdeck/plugin-api";

/** The wire records that set what a conversation runs on: `profile.bind` as
 * it opens, `config.update` at once on a switch, before any turn. */
const SETTINGS = ["profile.bind", "config.update"];

/**
 * A record may name the model, the effort or both: `/effort` writes the
 * effort alone, `/model` the model with the effort of before and then the new
 * effort. So the two are held apart. Any record with either one replaces the
 * effort, with nothing where it names none: an effort never outlives its
 * model. The records themselves then go through, after the slots are filled.
 */
export const kimiModelWatches: readonly TailWatch[] = SETTINGS.flatMap((type) => {
  const naming = (key: string) => [{ key: "type", equals: type }, { key }];
  const held = (name: string, key: string, keep: string): TailWatch => ({
    match: naming(key),
    keep: [keep],
    lane: "calls",
    context: true,
    name,
  });
  return [
    held("modelSet", "modelAlias", "modelAlias"),
    held("effortSet", "modelAlias", "thinkingEffort"),
    held("effortSet", "thinkingEffort", "thinkingEffort"),
    ...["modelAlias", "thinkingEffort"].map((key): TailWatch => ({ match: naming(key), keep: ["type"], lane: "calls" })),
  ];
});

/** What the conversation runs on, as its main wire last set it. A turn's
 * request says it again where it ran on that model: what was set before the
 * wire was read is a replay, which the host does not hear. */
export const kimiModel: AgentModel = {
  normalize(report) {
    const carried = carriedRecord(report);
    if (carried?.lane !== "calls") return null;
    const sessionId = isJsonRecord(report) ? asNonEmptyString(report.session) : undefined;
    const { modelSet, effortSet } = carried.context ?? {};
    const id = isJsonRecord(modelSet) ? asNonEmptyString(modelSet.modelAlias) : undefined;
    if (!sessionId || !id) return null;
    const { type, model, usageScope } = carried.record;
    // Only a turn's request confirms: kimi also books compactions and, since
    // 2.7, predictions. One on another model was sent before a switch or is
    // not the conversation's own.
    if (type === "usage.record" && (usageScope !== "turn" || model !== id)) return null;
    const effort = isJsonRecord(effortSet) ? asNonEmptyString(effortSet.thinkingEffort) : undefined;
    return { sessionId, choice: { id, ...(effort && { effort }) } };
  },
};
