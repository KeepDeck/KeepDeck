/** Validate host usage provenance without teaching application state any
 * agent schema. Strings are event ISO times; numbers are unix milliseconds.
 * A source cannot honestly postdate its receipt — rejecting future values
 * prevents a skewed session file from poisoning freshest-wins indefinitely. */
export function usageSourceTimestamp(
  value: unknown,
  receivedAt: number,
): number | null {
  let parsed: number;
  if (typeof value === "number") {
    parsed = value;
  } else if (typeof value === "string") {
    parsed = Date.parse(value);
  } else {
    return null;
  }
  return Number.isFinite(parsed) && parsed >= 0 && parsed <= receivedAt
    ? parsed
    : null;
}

/** The time a report received at `receivedAt` gets: when it says it was
 * taken, else its file's mtime. A replay with neither is of the epoch, so
 * that nothing old passes for current. `takenAt` is its own time alone. */
export function reportTimes(payload: Record<string, unknown>, receivedAt: number): { at: number; takenAt: number | null } {
  const takenAt = usageSourceTimestamp(payload.sourceAt, receivedAt);
  const sourceAt = takenAt ?? usageSourceTimestamp(payload.sourceMtimeMs, receivedAt);
  return { at: sourceAt ?? (payload.catchUp === true ? 0 : receivedAt), takenAt };
}
