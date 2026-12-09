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
 * terminal shown in that hole is sized to — less the `track` (CSS px) its
 * scrollbar takes beside the grid (the ScrollerStyle fact). A part of a
 * cell left over is not a cell. None for a hole too small to hold one cell
 * either way: a terminal is never sized to nothing, and such a hole shows
 * none.
 */
export function cellsOf(rect: CssRect, cell: CellMetrics, scale: number, track: number): Cells | null {
  const cols = Math.floor(((rect.width - track) * scale) / cell.width);
  const rows = Math.floor((rect.height * scale) / cell.height);
  return cols >= 1 && rows >= 1 ? { cols, rows } : null;
}

/** A box on the page, in CSS px from its hole's top-left. */
export interface CellBox {
  left: number;
  top: number;
  width: number;
  height: number;
}

/**
 * Where the cell at column `col`, row `row` of a terminal's view stands in
 * its hole, in CSS px — its cell measured in the window's physical pixels,
 * `scale` of them to a CSS px, as `cellsOf` counts them. Never smaller than
 * one CSS px either way: an input method gives up on a box with nothing in
 * it.
 */
export function cellBox(col: number, row: number, cell: CellMetrics, scale: number): CellBox {
  const width = cell.width / scale;
  const height = cell.height / scale;
  return { left: col * width, top: row * height, width: Math.max(1, width), height: Math.max(1, height) };
}
