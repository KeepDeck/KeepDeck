/** Command arguments are a FLAT bag of primitives, declared as data. The
 * declarative spec is deliberately minimal: enough to validate a call at the
 * registry and to project a command into an external tool schema (MCP) —
 * richer shapes would force every transport to grow with them. Declared
 * once, in the plugin contract a plugin's commands are declared by; these
 * are the host's names for them. */
import type { CommandArgs, CommandArgSpec, CommandArgType } from "@keepdeck/plugin-api";

export type { CommandArgs };
export type ArgType = CommandArgType;
export type ArgSpec = CommandArgSpec;

/** What a caller passes before it is checked: whatever a transport decoded
 * (MCP hands over JSON). The registry checks it against the specs. */
export type RawArgs = Readonly<Record<string, unknown>>;

/** Validate `args` against `specs`. Returns human-readable problems; empty
 * means valid. Unknown keys are errors, not ignored extras — a misspelled
 * optional argument that silently does nothing is worse than a rejection. */
export function validateArgs(specs: ArgSpec[], args: RawArgs): string[] {
  const errors: string[] = [];
  const byName = new Map(specs.map((s) => [s.name, s]));
  for (const key of Object.keys(args)) {
    if (!byName.has(key)) errors.push(`unknown argument "${key}"`);
  }
  for (const spec of specs) {
    const value = args[spec.name];
    if (value === undefined) {
      if (spec.required) errors.push(`missing required argument "${spec.name}"`);
      continue;
    }
    if (typeof value !== spec.type)
      errors.push(`argument "${spec.name}" must be a ${spec.type}`);
  }
  return errors;
}

/** `args` as a command runs with them, once `validateArgs` found nothing:
 * the primitive values, copied — what the check proved, held in a type that
 * says it. */
export function checkedArgs(args: RawArgs): CommandArgs {
  const checked: CommandArgs = {};
  for (const [key, value] of Object.entries(args)) {
    if (typeof value === "string" || typeof value === "boolean" || typeof value === "number") {
      checked[key] = value;
    }
  }
  return checked;
}
