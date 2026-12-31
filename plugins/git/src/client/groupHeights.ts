import { groupKeys, type Group, type Heading } from "./navigationModel";

export type GroupHeights = Partial<Record<Group, number>>;
export const rowHeight = 26;

export function readGroupHeights(value: unknown): GroupHeights {
  const result: GroupHeights = {};
  if (!value || typeof value !== "object" || Array.isArray(value)) return result;
  for (const group of groupKeys) {
    const weight: unknown = Object.getOwnPropertyDescriptor(value, group)?.value;
    if (typeof weight === "number" && weight > 0 && weight <= 100) result[group] = weight;
  }
  return result;
}

// Flex reserves one row per open list. Only the space above that minimum
// is divided by weight. Short lists start smaller than long lists.
export function groupLayout(headings: Heading[], saved: GroupHeights) {
  const open = headings.filter(heading => heading.entries.length);
  const weights: GroupHeights = {};
  let total = 0;
  for (const { group, count } of open) {
    const weight = saved[group] ?? Math.max(0.01, Math.min(8, count) - 1);
    weights[group] = weight;
    total += weight;
  }
  return headings.map(heading => {
    const index = open.indexOf(heading);
    const next = index < 0 ? undefined : open[index + 1];
    const weight = weights[heading.group] ?? 0;
    const pair = next && weight + (weights[next.group] ?? 0);
    return {
      heading,
      grow: total ? 100 * weight / total : 0,
      boundary: next && pair ? {
        upper: heading.group, lower: next.group, label: heading.label + " and " + next.label,
        weight, pair,
      } : undefined,
    };
  });
}

export type Boundary = NonNullable<ReturnType<typeof groupLayout>[number]["boundary"]>;

export function resizeGroups(saved: GroupHeights, { upper, lower, weight, pair }: Boundary, pixels: number, delta: number) {
  if (pixels <= 0 || !delta) return saved;
  // Keep the pair's combined share constant so all other lists stay put.
  const minimum = Math.max(pair - 100, pair * 0.0001);
  const next = Math.min(pair - minimum, Math.max(minimum, weight + pair * delta / pixels));
  if (next === weight) return saved;
  return { ...saved, [upper]: next, [lower]: pair - next };
}
