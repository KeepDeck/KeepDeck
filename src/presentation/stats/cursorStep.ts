/** Where a key takes the keyboard among things in a row or a grid, numbered
 * from `first` to `last`: to what `to` names for it, and at the ends no
 * further. Null for any other key. */
export function cursorStep<N extends number>(key: string, ends: { first: N; last: N }, to: Partial<Record<string, N>>): N | null {
  const next = to[key];
  return next === undefined ? null : between(next, ends);
}

/** Which of the things a key walks is the one Tab stops at: the one the
 * keyboard was on last, else the last of them. */
export function cursorStop(keys: readonly string[], last: string | null): number {
  const at = last === null ? -1 : keys.indexOf(last);
  return at < 0 ? keys.length - 1 : at;
}

/** Whether a key is pressed in a chord, which is the page's or the system's
 * and walks nothing. */
export function inChord(key: { metaKey: boolean; ctrlKey: boolean; altKey: boolean }): boolean {
  return key.metaKey || key.ctrlKey || key.altKey;
}

/** `value`, or the end it lies past. */
export function between<N extends number>(value: N, { first, last }: { first: N; last: N }): N {
  return value < first ? first : value > last ? last : value;
}
