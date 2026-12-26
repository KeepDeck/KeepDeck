import { isJsonRecord } from "../json.ts";
import type { TailWatch } from "./sessionTail.ts";

/** Walk a dotted path. Anything that is not an object on the way down ends
 * the walk — a store that changed a field's shape reads as absence rather
 * than as a crash. */
function at(record: unknown, path: string): unknown {
  let held: unknown = record;
  for (const segment of path.split(".")) {
    // An ARRAY is not an object here, however JavaScript classes it. The
    // segment would otherwise read as an index and `items.0` would resolve —
    // on this side only, since the host walks objects alone. A plugin would
    // then test a watch that works in its own suite and carries nothing in
    // production. Caught by the shared corpus on its first run.
    if (!isJsonRecord(held)) return undefined;
    held = held[segment];
  }
  return held;
}

/** Apply the native reader's watch rules to a test record. */
export function watchMatches(
  watch: TailWatch,
  record: Readonly<Record<string, unknown>>,
): boolean {
  return watch.match.every((clause) => {
    const value = at(record, clause.key);
    if (clause.equals !== undefined) return value === clause.equals;
    // Presence, and an empty string is not presence: a key written blank is
    // how several stores say "no value", and treating it as one would carry
    // records that say nothing.
    return value !== undefined && value !== null && value !== "";
  });
}

/**
 * The named fields and nothing else.
 *
 * A dotted name survives as a dotted KEY rather than rebuilding the nesting:
 * the carried record is a small flat thing to be read once, and reproducing
 * a shape would invite a dialect to expect the rest of it. What was asked
 * for is what arrives, under the name it was asked for.
 */
export function watchProject(
  watch: TailWatch,
  record: Readonly<Record<string, unknown>>,
): Record<string, unknown> {
  const kept: Record<string, unknown> = {};
  for (const key of watch.keep) {
    const value = at(record, key);
    if (value !== undefined) kept[key] = value;
  }
  return kept;
}
