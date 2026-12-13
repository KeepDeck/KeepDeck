import { describe, expect, it } from "vitest";
import { cellBox } from "./geometry";

const CELL = { width: 16, height: 32 };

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
