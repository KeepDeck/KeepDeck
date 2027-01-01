import type { Entry } from "./navigationModel";

export type TagOrder = "newest" | "oldest";

export function readTagOrder(value?: unknown): TagOrder {
  return value === "oldest" ? "oldest" : "newest";
}

const names = new Intl.Collator("en", { numeric: true });

function byName(a: Entry, b: Entry) {
  return names.compare(a.label, b.label) || (a.key === b.key ? 0 : a.key < b.key ? -1 : 1);
}

export function sortedTags(tags: readonly Entry[], order: TagOrder) {
  return [...tags].sort((a, b) => {
    const left = "oid" in a.item ? a.item.tagDate : undefined;
    const right = "oid" in b.item ? b.item.tagDate : undefined;
    if (left === right) return byName(a, b);
    if (left === undefined) return 1;
    if (right === undefined) return -1;
    return order === "newest" ? right - left : left - right;
  });
}
