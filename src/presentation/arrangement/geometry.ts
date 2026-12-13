import type { CellMetrics } from "../../ipc/generated/terminal/CellMetrics";

/** A box on the page, in CSS px from its hole's top-left. */
export interface CellBox {
  left: number;
  top: number;
  width: number;
  height: number;
}

/**
 * Where the cell at column `col`, row `row` of a terminal's view stands in
 * its hole, in CSS px — its cell measured in the window's physical pixels
 * (the display's CellMetrics fact), `scale` of them to a CSS px (its Scale
 * fact). Never smaller than one CSS px either way: an input method gives up
 * on a box with nothing in it.
 */
export function cellBox(col: number, row: number, cell: CellMetrics, scale: number): CellBox {
  const width = cell.width / scale;
  const height = cell.height / scale;
  return { left: col * width, top: row * height, width: Math.max(1, width), height: Math.max(1, height) };
}
