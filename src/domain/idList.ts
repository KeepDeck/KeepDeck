/** Whether two id lists name the same ids, in any order — for a list kept
 * as a set, where a reordering is no change. */
export function sameIds(a: readonly string[], b: readonly string[]): boolean {
  return a.length === b.length && a.every((id) => b.includes(id));
}

/** A list kept the latest first, once `id` is the latest: it goes to the
 * front, and what is not there any more (`isThere`) leaves. The same list
 * when `id` was the latest already. */
export function toFront(ids: readonly string[], id: string, isThere: (id: string) => boolean): readonly string[] {
  if (ids[0] === id) return ids;
  return [id, ...ids.filter((other) => other !== id && isThere(other))];
}
