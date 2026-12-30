const columns = ["graph", "refs", "message", "author", "date", "sha"] as const;
type GraphColumn = Exclude<typeof columns[number], "message">;
export type GraphWidths = Partial<Record<GraphColumn, number>>;

export function readGraphWidths(value: unknown): GraphWidths {
  const widths: GraphWidths = {};
  if (!value || typeof value !== "object" || Array.isArray(value)) return widths;
  for (const column of columns) {
    if (column === "message") continue;
    const width: unknown = Object.getOwnPropertyDescriptor(value, column)?.value;
    if (typeof width === "number" && Number.isInteger(width) && width > 0 && width <= 4096) widths[column] = width;
  }
  return widths;
}

export const columnLabels = {
  graph: "Graph", refs: "Branch / tag", message: "Message", author: "Author", date: "Date", sha: "SHA",
};
const visibleAt = { graph: 0, refs: 940, message: 0, author: 440, date: 690, sha: 218 };
const minimum = { graph: 48, refs: 70, message: 94, author: 66, date: 72, sha: 52 };

// The message fills the remainder. Shrink the other columns proportionally
// when a narrow dock can't fit their saved sizes, without rewriting them.
export function graphLayout(width: number, saved: GraphWidths = {}) {
  const keys = columns.filter(key => width >= visibleAt[key]);
  const sizes = {
    graph: width >= 440 ? 70 : 52, refs: 148, message: 0,
    author: Math.min(196, Math.round(width * 0.16)), date: 178, sha: 82,
  };
  let required = 0;
  let extra = 0;
  for (const key of keys) {
    required += minimum[key];
    if (key === "message") continue;
    sizes[key] = Math.max(minimum[key], saved[key] ?? sizes[key]);
    extra += sizes[key] - minimum[key];
  }
  const scale = extra ? Math.max(0, Math.min(1, (width - required) / extra)) : 1;
  let remaining = width;
  for (const key of keys) {
    if (key === "message") continue;
    sizes[key] = minimum[key] + Math.floor((sizes[key] - minimum[key]) * scale);
    remaining -= sizes[key];
  }
  sizes.message = Math.max(0, remaining);
  return { keys, sizes };
}

export function columnPair(layout: ReturnType<typeof graphLayout>, index: number) {
  const { keys, sizes } = layout;
  const left = keys[index];
  const right = keys[index + 1];
  if (!right) return;
  const total = sizes[left] + sizes[right];
  const min = minimum[left];
  const max = total - minimum[right];
  if (max <= min) return;
  return {
    left, right, min, max, width: sizes[left],
    resize(delta: number) {
      const width = Math.min(max, Math.max(min, sizes[left] + Math.round(delta)));
      return { ...sizes, [left]: width, [right]: total - width };
    },
  };
}
