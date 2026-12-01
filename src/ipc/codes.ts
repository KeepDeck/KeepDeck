/**
 * Whether a value thrown across IPC is one of a generated union's codes: its
 * tag (`kind`, or the store's `code`) is one the union names, as the value's
 * own field.
 *
 * The tags come as a `Record` over the generated union's, so a tag Rust adds
 * fails the compile until the guard names it — a guard never answers "no",
 * in silence, for a code it was never told of.
 */
export function taggedAs<Tag extends string>(value: unknown, field: "kind" | "code", tags: Readonly<Record<Tag, true>>): boolean {
  if (typeof value !== "object" || value === null) return false;
  const tag = (value as { kind?: unknown; code?: unknown })[field];
  return typeof tag === "string" && Object.prototype.hasOwnProperty.call(tags, tag);
}
