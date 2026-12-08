import { describe, expect, it } from "vitest";
import { heard, NO_FACTS, type SurfaceFacts } from "./surfaceFacts";
import { layoutOf, markerTransform, type MeasuredHole } from "./surfaceLayout";

/** The facts the window's display tells as it attaches, sizing every hole. */
const SIZED: SurfaceFacts = heard(heard(NO_FACTS, { kind: "cellMetrics", cell: { width: 16, height: 32 } }), { kind: "scale", scale: 2 });

const hole = (view: number, over: Partial<MeasuredHole> = {}): MeasuredHole => ({
  view,
  session: view * 10,
  rect: { x: 12, y: 40, width: 800, height: 480 },
  visibility: "visible",
  ...over,
});

describe("layoutOf — the layout the page's holes make", () => {
  it("shows each visible hole at its box, its terminal sized in cells", () => {
    const layout = layoutOf([hole(1), hole(2, { rect: { x: 820, y: 40, width: 400.5, height: 240 } })], SIZED);
    expect(layout.shown).toEqual([
      { view: 1, rect: { x: 12, y: 40, width: 800, height: 480 }, clip: null },
      { view: 2, rect: { x: 820, y: 40, width: 400.5, height: 240 }, clip: null },
    ]);
    expect(layout.terminals).toEqual([
      { view: 1, session: 10, cols: 100, rows: 30 },
      { view: 2, session: 20, cols: 50, rows: 15 },
    ]);
  });

  it("does not show a hole that is not visible: a hidden workspace keeps its holes' boxes", () => {
    const layout = layoutOf([hole(1, { visibility: "hidden" }), hole(2, { visibility: "collapse" }), hole(3)], SIZED);
    expect(layout.shown.map((placed) => placed.view)).toEqual([3]);
    expect(layout.terminals.map((terminal) => terminal.view)).toEqual([3]);
  });

  it("does not show a hole with no box, or one too small for a cell", () => {
    const empty = hole(1, { rect: { x: 0, y: 0, width: 0, height: 0 } });
    const sliver = hole(2, { rect: { x: 12, y: 40, width: 800, height: 15 } });
    expect(layoutOf([empty, sliver, hole(3)], SIZED).shown.map((placed) => placed.view)).toEqual([3]);
  });

  it("shows nothing until both the cell and the scale are known", () => {
    expect(layoutOf([hole(1)], NO_FACTS).shown).toEqual([]);
    expect(layoutOf([hole(1)], heard(NO_FACTS, { kind: "scale", scale: 2 })).shown).toEqual([]);
    expect(layoutOf([hole(1)], heard(NO_FACTS, { kind: "cellMetrics", cell: { width: 16, height: 32 } })).shown).toEqual([]);
  });

  it("has one key for one layout, and another for any change of a box, a size or a terminal", () => {
    const key = layoutOf([hole(1)], SIZED).key;
    expect(layoutOf([hole(1)], SIZED).key).toBe(key);
    // Hidden holes are no part of it.
    expect(layoutOf([hole(1), hole(2, { visibility: "hidden" })], SIZED).key).toBe(key);
    expect(layoutOf([hole(1, { rect: { x: 13, y: 40, width: 800, height: 480 } })], SIZED).key).not.toBe(key);
    expect(layoutOf([hole(1, { session: 11 })], SIZED).key).not.toBe(key);
    expect(layoutOf([hole(1)], heard(SIZED, { kind: "scale", scale: 1 })).key).not.toBe(key);
    expect(layoutOf([], SIZED).key).not.toBe(key);
  });
});

describe("markerTransform — where the epoch marker stands", () => {
  const format = { width: 3, height: 5, period: 128 };

  it("moves one marker width per epoch, round the period", () => {
    expect(markerTransform(0, format)).toBe("translateX(0px)");
    expect(markerTransform(1, format)).toBe("translateX(3px)");
    expect(markerTransform(127, format)).toBe("translateX(381px)");
    expect(markerTransform(128, format)).toBe("translateX(0px)");
    expect(markerTransform(130, format)).toBe("translateX(6px)");
  });
});
