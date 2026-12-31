import type { Entry } from "./navigationModel";

export const tagOrders = [
  { value: "newest", label: "Newest first", current: "Newest" },
  { value: "oldest", label: "Oldest first", current: "Oldest" },
  { value: "nameAsc", label: "Name A–Z", current: "A–Z" },
  { value: "nameDesc", label: "Name Z–A", current: "Z–A" },
] as const;
export type TagOrder = typeof tagOrders[number]["value"];

export function readTagOrder(value?: unknown): TagOrder {
  return tagOrders.find(option => option.value === value)?.value ?? "newest";
}

const names = new Intl.Collator("en", { numeric: true });

function byName(a: Entry, b: Entry) {
  return names.compare(a.label, b.label) || (a.key === b.key ? 0 : a.key < b.key ? -1 : 1);
}

export function sortedTags(tags: readonly Entry[], order: TagOrder) {
  return [...tags].sort((a, b) => {
    if (order === "nameAsc") return byName(a, b);
    if (order === "nameDesc") return byName(b, a);
    const left = "oid" in a.item ? a.item.tagDate : undefined;
    const right = "oid" in b.item ? b.item.tagDate : undefined;
    if (left === right) return byName(a, b);
    if (left === undefined) return 1;
    if (right === undefined) return -1;
    return order === "newest" ? right - left : left - right;
  });
}
