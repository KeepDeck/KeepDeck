const columns = ["graph", "refs", "message", "author", "sha", "date"] as const;
type GraphColumn = Exclude<typeof columns[number], "message">;
export type GraphWidths = Partial<Record<GraphColumn, number>>;
const maxWidth = 4096;

export function readGraphWidths(value: unknown): GraphWidths {
  const widths: GraphWidths = {};
  if (!value || typeof value !== "object" || Array.isArray(value)) return widths;
  for (const column of columns) {
    if (column === "message") continue;
    const width: unknown = Object.getOwnPropertyDescriptor(value, column)?.value;
    if (typeof width === "number" && Number.isInteger(width) && width > 0 && width <= maxWidth) widths[column] = width;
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
export function graphLayout(width: number, saved: GraphWidths = {}, laneWidth = 150) {
  const keys = columns.filter(key => width >= visibleAt[key]);
  const preferred = {
    graph: Math.max(52, Math.min(160, laneWidth + 10)), refs: 148, message: 0,
    author: Math.min(196, Math.round(width * 0.16)), date: 178, sha: 82,
  };
  let required = 0;
  let extra = 0;
  for (const key of keys) {
    required += minimum[key];
    if (key === "message") continue;
    preferred[key] = Math.max(minimum[key], saved[key] ?? preferred[key]);
    extra += preferred[key] - minimum[key];
  }
  const available = Math.max(0, width - required);
  const scale = extra ? Math.min(1, available / extra) : 1;
  const sizes = { ...preferred };
  let remaining = width;
  for (const key of keys) {
    if (key === "message") continue;
    sizes[key] = minimum[key] + Math.floor((sizes[key] - minimum[key]) * scale);
    remaining -= sizes[key];
  }
  sizes.message = Math.max(0, remaining);
  return { keys, sizes, width, saved, preferred, available, extra, scale, laneWidth };
}

export function columnPair(layout: ReturnType<typeof graphLayout>, index: number) {
  const { keys, sizes, preferred, saved, scale } = layout;
  const left = keys[index];
  const right = keys[index + 1];
  if (!right) return;
  const total = sizes[left] + sizes[right];
  const min = minimum[left];
  const max = total - minimum[right];
  if (max <= min) return;

  function preferences(delta: number): GraphWidths | undefined {
    const width = Math.min(max, Math.max(min, sizes[left] + Math.round(delta)));
    if (width === sizes[left]) return;
    if (left !== "message" && right !== "message") {
      // Transfer the drag in preferred pixels. Keeping the sum unchanged
      // preserves the scale of every other visible column.
      const sum = preferred[left] + preferred[right];
      const moved = preferred[left] + Math.round((width - sizes[left]) / scale);
      const next = Math.max(min, sum - maxWidth, Math.min(moved, maxWidth, sum - minimum[right]));
      if (next === preferred[left]) return;
      return { ...saved, [left]: next, [right]: sum - next };
    }

    // Message absorbs the remainder, so changing its neighbour changes
    // the scale too. Invert visible = available * extra / (others + extra).
    const key = left === "message" ? right : left;
    const wanted = (left === "message" ? total - width : width) - minimum[key];
    const others = layout.extra - (preferred[key] - minimum[key]);
    const remaining = layout.available - wanted;
    if (remaining <= 0 && others > 0) return;
    const extra = others <= remaining ? wanted : Math.ceil(wanted * others / remaining);
    const next = Math.min(maxWidth, minimum[key] + extra);
    if (next !== preferred[key]) return { ...saved, [key]: next };
  }

  return {
    left, right, min, max, preferences,
    resize(delta: number) {
      const next = preferences(delta);
      return next ? graphLayout(layout.width, next, layout.laneWidth).sizes : sizes;
    },
  };
}
