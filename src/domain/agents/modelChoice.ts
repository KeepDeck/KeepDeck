import type { ModelChoice } from "@keepdeck/plugin-api";
import { isObjectLike } from "../json";

/** A model choice as a stored or carried value spells it, or null for
 * anything else: an id, and an effort when it names one, neither empty. */
export function modelChoiceOf(value: unknown): ModelChoice | null {
  const named = (text: unknown): text is string => typeof text === "string" && text !== "";
  if (!isObjectLike(value) || !named(value.id)) return null;
  if (value.effort === undefined) return { id: value.id };
  return named(value.effort) ? { id: value.id, effort: value.effort } : null;
}
