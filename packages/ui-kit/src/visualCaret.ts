import type { SourceFile } from "@keepdeck/code-kit";
import { clusterStart, rowFor, type SourceSelection } from "./sourceSelection";
import { LINE_HEIGHT } from "./useCodeLayout";

type Side = SourceSelection["side"];

interface Destination {
  line: number;
  /** Negative rows count from the last fragment when entering from below. */
  row: number;
  x: number;
}

export interface Caret {
  focus: number;
  goal?: number;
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
  function glyph(column: number) {
    let lo = 0;
    let hi = runs.length;
    while (lo + 1 < hi) {
      const mid = (lo + hi) >>> 1;
      if (runs[mid].start <= column) lo = mid;
      else hi = mid;
    }
    const run = runs[lo];
    range.setStart(run.node, column - run.start);
    range.setEnd(run.node, column - run.start + 1);
    const rect = range.getBoundingClientRect();
    const row = Math.floor((rect.top + rect.height / 2 - box.top) / LINE_HEIGHT);
    return { row, left: rect.left - box.left, right: rect.right - box.left, height: rect.height };
  }
  // An empty line is painted with a placeholder space.
  const last = glyph(Math.max(0, text.length - 1));
  if (!last.height) return null;
  function point(caret: Caret) {
    const column = Math.min(text.length, caret.focus - start);
    if (column > 0 && (column === text.length || caret.trailing)) {
      const end = glyph(column - 1);
      return { x: end.right, row: end.row };
    }
    const next = glyph(column);
    return { x: next.left, row: next.row };
  }
  function nearest(row: number, x: number): Caret {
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
    return { focus: start + column, goal: x, trailing: column < text.length && glyph(column).row > row };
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
  const { focus, trailing } = view.nearest(row, x - view.box.left);
  return { focus, trailing };
}

export function firstVisible(panel: HTMLElement, side: Side, source: SourceFile, line: number) {
  const cell = codeCell(panel, side, line);
  const top = panel.getBoundingClientRect().top;
  if (cell && cell.getBoundingClientRect().top < top) {
    const view = layout(cell, source, line);
    if (view) return view.nearest(Math.min(view.last, Math.floor((top - view.box.top) / LINE_HEIGHT)), 0).focus;
  }
  return source.starts[line];
}

export function vertical(panel: HTMLElement, side: Side, source: SourceFile, caret: Caret, steps: number, last: number): Caret | null {
  let target = caret.pending;
  if (!target || "steps" in target) {
    const distance = steps + (target?.steps ?? 0);
    const line = Math.min(last, rowFor(source, caret.focus));
    const cell = codeCell(panel, side, line);
    // Scrolling can retire the origin independently of the selection. Keep
    // its exact offset and affinity until reveal mounts that one row again.
    if (!cell) return { ...caret, pending: { steps: distance } };
    const view = layout(cell, source, line);
    if (!view) return null;
    const point = view.point(caret);
    target = { line, row: point.row + distance, x: caret.goal ?? point.x };
    if (target.row >= 0 && target.row <= view.last) return view.nearest(target.row, target.x);
    if (target.row < 0) target.line--;
    else {
      target.line++;
      target.row -= view.last + 1;
    }
  }
  const { x } = target;
  let { line, row } = target;
  while (line >= 0 && line <= last) {
    const cell = codeCell(panel, side, line);
    // Let the virtualizer mount the next window or open folded context.
    if (!cell) return { focus: source.starts[line], goal: x, pending: { line, row, x } };
    const view = layout(cell, source, line);
    if (!view) return null;
    const next = row < 0 ? view.last + 1 + row : row;
    if (next >= 0 && next <= view.last) return view.nearest(next, x);
    line += next < 0 ? -1 : 1;
    row = next < 0 ? next : next - view.last - 1;
  }
  return { focus: line < 0 ? 0 : source.text.length, goal: x };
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
