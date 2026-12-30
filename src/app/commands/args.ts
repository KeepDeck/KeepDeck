import type { ArgSpec, CommandArgs, RawArgs } from "../../domain/commands";
import { unknownArgument } from "../../presentation/commandFailure";

/** Validate `args` against `specs`. Returns human-readable problems; empty
 * means valid. Unknown keys are errors, not ignored extras — a misspelled
 * optional argument that silently does nothing is worse than a rejection. */
export function validateArgs(specs: ArgSpec[], args: RawArgs): string[] {
  const errors: string[] = [];
  const byName = new Map(specs.map((s) => [s.name, s]));
  if (Object.keys(args).some((key) => !byName.has(key))) errors.push(unknownArgument);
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
