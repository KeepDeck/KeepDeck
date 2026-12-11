import { describe, expect, it } from "vitest";
import { stageCut } from "./covers";
import { heard, NO_FACTS, type SurfaceFacts } from "./surfaceFacts";
import { layoutOf, markerTransform, sends, type Covers, type MeasuredHole } from "./surfaceLayout";

/** The facts the window's display tells as it attaches, sizing every hole:
 * its scale, then the cell it measures at it. */
const SIZED: SurfaceFacts = heard(heard(NO_FACTS, { kind: "scale", scale: 2 }), { kind: "cellMetrics", cell: { width: 16, height: 32 } });

const hole = (view: number, over: Partial<MeasuredHole> = {}): MeasuredHole => ({
  view,
  session: view * 10,
  input: true,
  rect: { x: 12, y: 40, width: 800, height: 480 },
  visibility: "visible",
  staged: false,
  docked: false,
  ...over,
});

/** Nothing over the holes: no scrim, no stage. */
const BARE: Covers = { blur: 0, cut: null };

/** The layout of `holes` with nothing over them, letting no view go. */
const bare = (holes: readonly MeasuredHole[], facts: SurfaceFacts) => layoutOf(holes, facts, BARE, []);

describe("layoutOf — the layout the page's holes make", () => {
  it("shows each visible hole at its box, its terminal sized in cells", () => {
    const layout = bare([hole(1), hole(2, { rect: { x: 820, y: 40, width: 400.5, height: 240 } })], SIZED);
    expect(layout.shown).toEqual([
      { view: 1, rect: { x: 12, y: 40, width: 800, height: 480 }, clip: null },
      { view: 2, rect: { x: 820, y: 40, width: 400.5, height: 240 }, clip: null },
    ]);
    expect(layout.terminals).toEqual([
      { view: 1, session: 10, cols: 100, rows: 30, input: true },
      { view: 2, session: 20, cols: 50, rows: 15, input: true },
    ]);
  });

  it("lists each terminal taking input as its hole does", () => {
    const layout = bare([hole(1, { input: false }), hole(2)], SIZED);
    expect(layout.terminals.map(({ view, input }) => [view, input])).toEqual([
      [1, false],
      [2, true],
    ]);
  });

  it("sizes each terminal to the cells left beside its scrollbar's track", () => {
    const legacy = heard(SIZED, { kind: "scrollerStyle", style: "legacy", track: 15 });
    expect(bare([hole(1)], legacy).terminals).toEqual([{ view: 1, session: 10, cols: 98, rows: 30, input: true }]);
    expect(bare([hole(1)], legacy).shown).toEqual(bare([hole(1)], SIZED).shown);
  });

  it("does not show a hole that is not visible: a hidden workspace keeps its holes' boxes", () => {
    const layout = bare([hole(1, { visibility: "hidden" }), hole(2, { visibility: "collapse" }), hole(3)], SIZED);
    expect(layout.shown.map((placed) => placed.view)).toEqual([3]);
    expect(layout.terminals.map((terminal) => terminal.view)).toEqual([3]);
  });

  it("does not show a hole with no box, or one too small for a cell", () => {
    const empty = hole(1, { rect: { x: 0, y: 0, width: 0, height: 0 } });
    const sliver = hole(2, { rect: { x: 12, y: 40, width: 800, height: 15 } });
    expect(bare([empty, sliver, hole(3)], SIZED).shown.map((placed) => placed.view)).toEqual([3]);
  });

  it("shows nothing until the display's cell is known with the scale it was measured at", () => {
    expect(bare([hole(1)], NO_FACTS).shown).toEqual([]);
    expect(bare([hole(1)], heard(NO_FACTS, { kind: "scale", scale: 2 })).shown).toEqual([]);
    expect(bare([hole(1)], heard(NO_FACTS, { kind: "cellMetrics", cell: { width: 16, height: 32 } })).shown).toEqual([]);
  });

  it("counts a hole in the cell of the scale it was measured at, never in a newer scale", () => {
    // The window moves to a 1x screen: the display says the scale, then the
    // cell it measures at it. A frame between the two sizes every hole as it
    // was — not in a 2x cell at 1x, half of it.
    const rescaled = heard(SIZED, { kind: "scale", scale: 1 });
    expect(bare([hole(1)], rescaled).terminals).toEqual([{ view: 1, session: 10, cols: 100, rows: 30, input: true }]);
    expect(bare([hole(1)], rescaled).key).toBe(bare([hole(1)], SIZED).key);
    // Its own cell come, the hole is counted in it.
    const measured = heard(rescaled, { kind: "cellMetrics", cell: { width: 9, height: 17 } });
    expect(bare([hole(1)], measured).terminals).toEqual([{ view: 1, session: 10, cols: 88, rows: 28, input: true }]);
  });

  it("has one key for one layout, and another for any change of a box, a size or a terminal", () => {
    const key = bare([hole(1)], SIZED).key;
    expect(bare([hole(1)], SIZED).key).toBe(key);
    // Hidden holes are no part of it.
    expect(bare([hole(1), hole(2, { visibility: "hidden" })], SIZED).key).toBe(key);
    expect(bare([hole(1, { rect: { x: 13, y: 40, width: 800, height: 480 } })], SIZED).key).not.toBe(key);
    expect(bare([hole(1, { session: 11 })], SIZED).key).not.toBe(key);
    expect(bare([hole(1, { input: false })], SIZED).key).not.toBe(key);
    expect(bare([hole(1)], heard(heard(SIZED, { kind: "scale", scale: 1 }), { kind: "cellMetrics", cell: { width: 16, height: 32 } })).key).not.toBe(key);
    expect(bare([], SIZED).key).not.toBe(key);
  });

  it("carries the blur over every terminal, and a change of blur alone is a new layout", () => {
    const sharp = bare([hole(1)], SIZED);
    const blurred = layoutOf([hole(1)], SIZED, { ...BARE, blur: 2 }, []);
    expect([sharp.blur, blurred.blur]).toEqual([0, 2]);
    expect(blurred.shown).toEqual(sharp.shown);
    expect(blurred.key).not.toBe(sharp.key);
    expect(layoutOf([hole(1)], SIZED, { ...BARE, blur: 2 }, []).key).toBe(blurred.key);
  });

  it("cuts the dock's floor under each hole shown in the dock, and under no other", () => {
    const docked = hole(1, { rect: { x: 1185, y: 300, width: 315, height: 588 }, docked: true });
    const hidden = hole(2, { docked: true, visibility: "hidden" });
    const sliver = hole(3, { rect: { x: 1185, y: 40, width: 315, height: 15 }, docked: true });
    const layout = bare([docked, hidden, sliver, hole(4)], SIZED);
    expect(layout.docked).toEqual([docked.rect]);
    // Nothing shown in the dock, the floor is whole.
    expect(bare([hidden, hole(4)], SIZED).docked).toEqual([]);
  });

  describe("under the floating dock", () => {
    // The stage, and the dock over its right 340 px.
    const covers: Covers = { blur: 0, cut: stageCut({ x: 0, y: 0, width: 1200, height: 800 }, { x: 860, y: 0, width: 340, height: 800 }) };

    it("shows the part of a hole on the stage the dock leaves, its terminal at the hole's size", () => {
      const across = hole(1, { rect: { x: 540, y: 40, width: 640, height: 352 }, staged: true });
      const layout = layoutOf([across, hole(2, { staged: true })], SIZED, covers, []);
      expect(layout.shown).toEqual([
        { view: 1, rect: across.rect, clip: { x: 540, y: 40, width: 320, height: 352 } },
        { view: 2, rect: hole(2).rect, clip: null },
      ]);
      expect(layout.terminals.map(({ cols, rows }) => [cols, rows])).toEqual([
        [80, 22],
        [100, 30],
      ]);
    });

    it("does not show a hole on the stage wholly under the dock", () => {
      const under = hole(1, { rect: { x: 900, y: 40, width: 240, height: 160 }, staged: true });
      const layout = layoutOf([under, hole(2, { staged: true })], SIZED, covers, []);
      expect(layout.shown.map((placed) => placed.view)).toEqual([2]);
      expect(layout.terminals.map((terminal) => terminal.view)).toEqual([2]);
    });

    it("never cuts a hole off the stage", () => {
      const off = hole(1, { rect: { x: 900, y: 40, width: 240, height: 160 } });
      expect(layoutOf([off], SIZED, covers, []).shown).toEqual([{ view: 1, rect: off.rect, clip: null }]);
    });

    it("cuts nothing while the page has no stage", () => {
      const under = hole(1, { rect: { x: 900, y: 40, width: 240, height: 160 }, staged: true });
      expect(layoutOf([under], SIZED, BARE, []).shown).toEqual([{ view: 1, rect: under.rect, clip: null }]);
    });
  });
});

describe("sends — whether a frame's layout is sent", () => {
  it("sends a layout that differs from the one sent last, or lets a view go though nothing moved", () => {
    const layout = bare([hole(1)], SIZED);
    expect(sends(layout, null)).toBe(true);
    expect(sends(layout, layout.key)).toBe(false);
    expect(sends(bare([hole(1), hole(2)], SIZED), layout.key)).toBe(true);
    // A hole let go while hidden moves nothing: its layout's key is the
    // last one's, and it is sent all the same — the key holds no view let go.
    const letting = layoutOf([hole(1)], SIZED, BARE, [2]);
    expect([letting.key, letting.gone]).toEqual([layout.key, [2]]);
    expect(sends(letting, layout.key)).toBe(true);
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
