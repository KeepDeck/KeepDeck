import type { CellMetrics } from "../../ipc/generated/terminal/CellMetrics";
import type { CssRect } from "../../ipc/generated/terminal/CssRect";

/** A terminal's size in its cells. */
export interface Cells {
  cols: number;
  rows: number;
}

/**
 * How many whole cells of a terminal a hole of `rect` (CSS px) holds, its
 * cell measured in the window's physical pixels (the display's CellMetrics
 * fact) and `scale` physical pixels to a CSS px (its Scale fact) — what the
 * terminal shown in that hole is sized to. A part of a cell left over is
 * not a cell. None for a hole too small to hold one cell either way: a
 * terminal is never sized to nothing, and such a hole shows none.
 */
export function cellsOf(rect: CssRect, cell: CellMetrics, scale: number): Cells | null {
  const cols = Math.floor((rect.width * scale) / cell.width);
  const rows = Math.floor((rect.height * scale) / cell.height);
  return cols >= 1 && rows >= 1 ? { cols, rows } : null;
}
