/**
 * The heading of the group the item at `index` is in: the nearest item at
 * or before it that `heads` says starts a group — what a VirtualList's
 * `sticky.render` draws for the first row in view, with the same `heads`
 * its `sticky` is given. An index past the end reads as the last item.
 * Null before the first heading.
 */
export function headingAt<T, H extends T>(items: readonly T[], index: number, heads: (item: T) => item is H): H | null;
export function headingAt<T>(items: readonly T[], index: number, heads: (item: T) => boolean): T | null;
export function headingAt<T>(items: readonly T[], index: number, heads: (item: T) => boolean): T | null {
  return items[headingIndexAt(items, index, heads)] ?? null;
}

/** Where that heading stands among the items; -1 before the first. */
export function headingIndexAt<T>(items: readonly T[], index: number, heads: (item: T) => boolean): number {
  let at = Math.min(index, items.length - 1);
  while (at >= 0 && !heads(items[at])) at--;
  return at;
}
