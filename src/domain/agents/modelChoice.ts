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

/** Whether two choices are one; null is the CLI's own settings. */
export function sameModelChoice(a: ModelChoice | null | undefined, b: ModelChoice | null | undefined): boolean {
  return a?.id === b?.id && a?.effort === b?.effort;
}

/** How a command names no model: the agent's CLI starts on its own setting. */
export const CLI_DEFAULT = "cli-default";
const BY_ID = "id:";

/** A model as a command names it. The prefix keeps an agent's own ids apart
 * from the word above. */
export function modelName(id: string): string {
  return `${BY_ID}${id}`;
}

/** The model a command names: its id, `CLI_DEFAULT`, or null for neither
 * form. */
export function modelNamed(name: string): { id: string } | typeof CLI_DEFAULT | null {
  if (name === CLI_DEFAULT) return CLI_DEFAULT;
  const id = name.startsWith(BY_ID) ? name.slice(BY_ID.length) : "";
  return id.trim() ? { id } : null;
}
