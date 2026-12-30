import type { SourceFile } from "@keepdeck/code-kit";
import { clusterAt, clusterStart, rowFor, type SourceSelection } from "./sourceSelection";
import { LINE_HEIGHT } from "./useCodeLayout";

type Side = SourceSelection["side"];

// A fast gate for lines that can contain right-to-left runs. The browser
// decides their actual visual order, including numbers and punctuation.
const bidi = /[\u0590-\u08ff\u200f\u202a-\u202e\u2066-\u2069\ufb1d-\ufdff\ufe70-\ufeff\u{10800}-\u{10fff}\u{1e800}-\u{1eeff}]/u;

interface Goal {
  x: number;
  /** A shared bidi boundary can be the left and right edge of different offsets. */
  leftEdge?: boolean;
  /** Selection marks can change fractional glyph bounds on the return trip. */
  origin?: { focus: number; trailing?: boolean };
}

interface Destination {
  line: number;
  /** Negative rows count from the last fragment when entering from below. */
  row: number;
  goal: Goal;
}

export interface Caret {
  focus: number;
  goal?: Goal;
  /** At a soft break the same source offset has two visual positions. */
  trailing?: boolean;
  pending?: Destination | { steps: number };
}

export function codeCell(panel: HTMLElement, side: Side, line: number) {
  return panel.querySelector<HTMLElement>(`[data-line="${line}"][data-side="${side}"]`);
}

/** Measure text, not the stretched grid cell. Token and mark boundaries
 * are unrelated to either grapheme boundaries or soft line breaks. */
function layout(cell: HTMLElement, source: SourceFile, line: number) {
  const box = cell.getBoundingClientRect();
  const start = source.starts[line];
  const text = source.line(line);
  const runs: { node: Text; start: number }[] = [];
  const walker = document.createTreeWalker(cell, NodeFilter.SHOW_TEXT);
  let length = 0;
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    if (node instanceof Text && node.length) {
      runs.push({ node, start: length });
      length += node.length;
    }
  }
  if (!runs.length || length < text.length) return null;
  const range = document.createRange();
  function runAt(column: number) {
    let lo = 0;
    let hi = runs.length;
    while (lo + 1 < hi) {
      const mid = (lo + hi) >>> 1;
      if (runs[mid].start <= column) lo = mid;
      else hi = mid;
    }
    return runs[lo];
  }
  function span(from: number, to: number) {
    const first = runAt(from);
    const last = runAt(to - 1);
    range.setStart(first.node, from - first.start);
    range.setEnd(last.node, to - last.start);
    return range;
  }
  function visualRow(rect: DOMRect) {
    return Math.floor((rect.top + rect.height / 2 - box.top) / LINE_HEIGHT);
  }
  const mixed = bidi.test(text);
  function glyph(column: number) {
    const unit = span(column, column + 1);
    // In WebKit a zero-width fragment can extend the union across a
    // directional run on the same row, or across a soft break.
    let rect = mixed ? undefined : unit.getBoundingClientRect();
    if (!rect || rect.height > LINE_HEIGHT) {
      for (const part of unit.getClientRects()) {
        if (part.width && part.height) {
          rect = part;
          break;
        }
      }
    }
    // Keep an isolated zero-width character measurable.
    rect ??= unit.getBoundingClientRect();
    return { row: visualRow(rect), left: rect.left - box.left, right: rect.right - box.left, height: rect.height };
  }
  // An empty line is painted with a placeholder space.
  const last = glyph(Math.max(0, text.length - 1));
  if (!last.height) return null;
  function edges(column: number) {
    const cluster = mixed ? clusterAt(text, column) : undefined;
    const first = cluster?.index ?? column;
    const part = glyph(first);
    let backwards = false;
    if (cluster) {
      // Neighbours share an edge inside a directional run. Use the base
      // letter for isolated RTL graphemes, including a one-letter wrap.
      const following = first + cluster.segment.length;
      const prev = first > 0 ? glyph(first - 1) : null;
      const next = following < text.length ? glyph(following) : null;
      backwards = (prev?.row === part.row && prev.right > prev.left && prev.left === part.right)
        || (next?.row === part.row && next.right > next.left && next.right === part.left)
        || (bidi.test(cluster.segment) && /\p{Letter}/u.test(cluster.segment));
    }
    return { row: part.row, begin: backwards ? part.right : part.left, end: backwards ? part.left : part.right };
  }
  function point(caret: Caret) {
    const column = Math.min(text.length, caret.focus - start);
    if (column > 0 && (column === text.length || caret.trailing)) {
      const previous = edges(column - 1);
      return { x: previous.end, row: previous.row, leftEdge: previous.end < previous.begin };
    }
    const next = edges(column);
    return { x: next.begin, row: next.row, leftEdge: next.begin < next.end };
  }
  function rowStart(row: number) {
    let lo = 0;
    let hi = text.length;
    while (lo < hi) {
      const mid = (lo + hi) >>> 1;
      if (glyph(mid).row < row) lo = mid + 1;
      else hi = mid;
    }
    return lo;
  }

  function nearestBidi(row: number, goal: Goal): Caret {
    const { x, leftEdge, origin } = goal;
    if (origin && origin.focus >= start && origin.focus <= start + text.length && point(origin).row === row) {
      return { ...origin, goal };
    }
    function score(left: number, right: number) {
      // Fractional boxes can overlap. An exact match on the requested
      // physical edge wins over the interior of its neighbour.
      if (leftEdge !== undefined && left < right) {
        if (x === (leftEdge ? left : right)) return -2;
        if (left < x && x < right) return -1;
      }
      return Math.max(left - x, x - right, 0);
    }
    // A logical interval can occupy several disjoint visual runs. Compare
    // their individual boxes, never the gap inside their bounding rectangle.
    function distance(from: number, to: number) {
      let best = Infinity;
      for (const rect of span(from, to).getClientRects()) {
        if (!rect.width || !rect.height || visualRow(rect) !== row) continue;
        best = Math.min(best, score(rect.left - box.left, rect.right - box.left));
      }
      return best;
    }
    let lo = row === 0 ? 0 : rowStart(row);
    let hi = row === last.row ? text.length : rowStart(row + 1);
    while (hi - lo > 8) {
      const mid = (lo + hi) >>> 1;
      if (distance(lo, mid) <= distance(mid, hi)) hi = mid;
      else lo = mid;
    }
    let best = Infinity;
    let column = lo;
    for (let i = lo; i < hi; i++) {
      const part = glyph(i);
      const delta = score(part.left, part.right);
      if (delta < best) {
        best = delta;
        column = i;
      }
    }
    const cluster = clusterAt(text, column);
    const first = cluster?.index ?? column;
    const edge = edges(first);
    const trailing = Math.abs(edge.end - x) < Math.abs(edge.begin - x);
    const offset = first + (trailing ? cluster?.segment.length ?? 0 : 0);
    return { focus: start + offset, goal, trailing };
  }

  function nearest(row: number, goal: Goal): Caret {
    if (mixed) return nearestBidi(row, goal);
    const { x } = goal;
    // Find the insertion point in logarithmically many glyph measurements,
    // even for a single source line spanning thousands of fragments.
    let lo = 0;
    let hi = text.length;
    while (lo < hi) {
      const mid = (lo + hi) >>> 1;
      const part = glyph(mid);
      if (part.row < row || (part.row === row && (part.left + part.right) / 2 < x)) lo = mid + 1;
      else hi = mid;
    }
    const column = clusterStart(text, lo);
    return { focus: start + column, goal, trailing: column < text.length && glyph(column).row > row };
  }
  return { point, nearest, last: last.row, box };
}

/** The last insertion point of a wrapped fragment shares an offset with
 * the start of the next. Keep the clicked edge, but start a new vertical
 * goal at the snapped glyph rather than at the raw pointer coordinate. */
export function hitCaret(cell: HTMLElement, source: SourceFile, line: number, x: number, y: number): Caret | null {
  const view = layout(cell, source, line);
  if (!view) return null;
  const row = Math.max(0, Math.min(view.last, Math.floor((y - view.box.top) / LINE_HEIGHT)));
  const { focus, trailing } = view.nearest(row, { x: x - view.box.left });
  return { focus, trailing };
}

export function firstVisible(panel: HTMLElement, side: Side, source: SourceFile, line: number) {
  const cell = codeCell(panel, side, line);
  const top = panel.getBoundingClientRect().top;
  if (cell && cell.getBoundingClientRect().top < top) {
    const view = layout(cell, source, line);
    if (view) return view.nearest(Math.min(view.last, Math.floor((top - view.box.top) / LINE_HEIGHT)), { x: 0 }).focus;
  }
  return source.starts[line];
}

export function vertical(panel: HTMLElement, side: Side, source: SourceFile, caret: Caret, steps: number, last: number): Caret | null {
  let target = caret.pending;
  if (!target || "steps" in target) {
    const distance = target?.steps ?? steps;
    const line = Math.min(last, rowFor(source, caret.focus));
    const cell = codeCell(panel, side, line);
    // Scrolling can retire the origin independently of the selection. Keep
    // its exact offset and affinity until reveal mounts that one row again.
    if (!cell) return { ...caret, pending: { steps: distance } };
    const view = layout(cell, source, line);
    if (!view) return null;
    const point = view.point(caret);
    const goal = caret.goal ?? {
      x: point.x, leftEdge: point.leftEdge, origin: { focus: caret.focus, trailing: caret.trailing },
    };
    target = { line, row: point.row + distance, goal };
    if (target.row >= 0 && target.row <= view.last) return view.nearest(target.row, goal);
    if (target.row < 0) target.line--;
    else {
      target.line++;
      target.row -= view.last + 1;
    }
  }
  const { goal } = target;
  let { line, row } = target;
  while (line >= 0 && line <= last) {
    const cell = codeCell(panel, side, line);
    // Let the virtualizer mount the next window or open folded context.
    if (!cell) return { focus: source.starts[line], goal, pending: { line, row, goal } };
    const view = layout(cell, source, line);
    if (!view) return null;
    const next = row < 0 ? view.last + 1 + row : row;
    if (next >= 0 && next <= view.last) return view.nearest(next, goal);
    line += next < 0 ? -1 : 1;
    row = next < 0 ? next : next - view.last - 1;
  }
  return { focus: line < 0 ? 0 : source.text.length, goal };
}

export function paintCaret(panel: HTMLElement, cell: HTMLElement, source: SourceFile, line: number, caret: Caret, reveal: boolean) {
  const view = layout(cell, source, line);
  if (!view) return;
  const { row, x } = view.point(caret);
  const top = row * LINE_HEIGHT;
  cell.style.setProperty("--kd-caret-x", x + "px");
  cell.style.setProperty("--kd-caret-y", top + "px");
  cell.dataset.caret = "";
  if (!reveal) return;
  const box = panel.getBoundingClientRect();
  const y = view.box.top + top - box.top;
  const left = view.box.left + x - box.left;
  const gutter = cell.previousElementSibling?.getBoundingClientRect().width ?? 0;
  if (y < 0) panel.scrollTop += y;
  else if (y + LINE_HEIGHT > panel.clientHeight) panel.scrollTop += y + LINE_HEIGHT - panel.clientHeight;
  if (left < gutter) panel.scrollLeft += left - gutter;
  else if (left + 2 > panel.clientWidth) panel.scrollLeft += left + 2 - panel.clientWidth;
}
