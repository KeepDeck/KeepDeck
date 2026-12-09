import { describe, expect, it } from "vitest";
import { cellBox, cellsOf } from "./geometry";

const CELL = { width: 16, height: 32 };
const rect = (width: number, height: number) => ({ x: 12, y: 40, width, height });

describe("cellsOf — a hole's size in a terminal's cells", () => {
  it("counts the cells the hole holds in physical pixels", () => {
    // 800 × 480 CSS px at 2× is 1600 × 960 physical px: 100 cells of 16, 30 of 32.
    expect(cellsOf(rect(800, 480), CELL, 2, 0)).toEqual({ cols: 100, rows: 30 });
    // The same hole at 1× holds half as many either way.
    expect(cellsOf(rect(800, 480), CELL, 1, 0)).toEqual({ cols: 50, rows: 15 });
  });

  it("leaves out the track a scrollbar beside the grid takes", () => {
    // 15 CSS px of 800 left to the track: 785 at 2× is 1570 physical px, 98 cells.
    expect(cellsOf(rect(800, 480), CELL, 2, 15)).toEqual({ cols: 98, rows: 30 });
    expect(cellsOf(rect(23, 480), CELL, 2, 15)).toEqual({ cols: 1, rows: 30 });
    expect(cellsOf(rect(22.9, 480), CELL, 2, 15)).toBeNull();
  });

  it("drops what is left over of a cell", () => {
    expect(cellsOf(rect(807.5, 495.9), CELL, 2, 0)).toEqual({ cols: 100, rows: 30 });
    expect(cellsOf(rect(799.9, 479.9), CELL, 2, 0)).toEqual({ cols: 99, rows: 29 });
  });

  it("sizes nothing from a hole too small for one cell, or with no box at all", () => {
    expect(cellsOf(rect(7.9, 480), CELL, 2, 0)).toBeNull();
    expect(cellsOf(rect(800, 15.9), CELL, 2, 0)).toBeNull();
    expect(cellsOf(rect(0, 0), CELL, 2, 0)).toBeNull();
    expect(cellsOf(rect(8, 16), CELL, 2, 0)).toEqual({ cols: 1, rows: 1 });
  });
});

describe("cellBox — where a cell of a terminal stands in its hole", () => {
  it("places the cell in CSS px, its cell measured in physical pixels", () => {
    // A 16 × 32 cell at 2× is 8 × 16 CSS px: column 10, row 3 is 80 px in, 48 down.
    expect(cellBox(10, 3, CELL, 2)).toEqual({ left: 80, top: 48, width: 8, height: 16 });
    expect(cellBox(0, 0, CELL, 1)).toEqual({ left: 0, top: 0, width: 16, height: 32 });
  });

  it("is never smaller than one CSS px", () => {
    expect(cellBox(2, 2, { width: 1, height: 1 }, 4)).toEqual({ left: 0.5, top: 0.5, width: 1, height: 1 });
  });
});
