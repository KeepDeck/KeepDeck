import { describe, expect, it } from "vitest";
import { cellsOf } from "./geometry";

const CELL = { width: 16, height: 32 };
const rect = (width: number, height: number) => ({ x: 12, y: 40, width, height });

describe("cellsOf — a hole's size in a terminal's cells", () => {
  it("counts the cells the hole holds in physical pixels", () => {
    // 800 × 480 CSS px at 2× is 1600 × 960 physical px: 100 cells of 16, 30 of 32.
    expect(cellsOf(rect(800, 480), CELL, 2)).toEqual({ cols: 100, rows: 30 });
    // The same hole at 1× holds half as many either way.
    expect(cellsOf(rect(800, 480), CELL, 1)).toEqual({ cols: 50, rows: 15 });
  });

  it("drops what is left over of a cell", () => {
    expect(cellsOf(rect(807.5, 495.9), CELL, 2)).toEqual({ cols: 100, rows: 30 });
    expect(cellsOf(rect(799.9, 479.9), CELL, 2)).toEqual({ cols: 99, rows: 29 });
  });

  it("sizes nothing from a hole too small for one cell, or with no box at all", () => {
    expect(cellsOf(rect(7.9, 480), CELL, 2)).toBeNull();
    expect(cellsOf(rect(800, 15.9), CELL, 2)).toBeNull();
    expect(cellsOf(rect(0, 0), CELL, 2)).toBeNull();
    expect(cellsOf(rect(8, 16), CELL, 2)).toEqual({ cols: 1, rows: 1 });
  });
});
