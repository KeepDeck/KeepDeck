/** Where a key takes the keyboard among things in a row or a grid, numbered
 * from `first` to `last`: to what `to` names for it, and at the ends no
 * further. Null for any other key. */
export function cursorStep<N extends number>(key: string, ends: { first: N; last: N }, to: Partial<Record<string, N>>): N | null {
  const next = to[key];
  return next === undefined ? null : between(next, ends);
}

/** `value`, or the end it lies past. */
export function between<N extends number>(value: N, { first, last }: { first: N; last: N }): N {
  return value < first ? first : value > last ? last : value;
}
