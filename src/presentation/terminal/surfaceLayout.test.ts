import { describe, expect, it } from "vitest";
import type { HoleForm } from "../../ipc/generated/terminal/HoleForm";
import { stageCut } from "./covers";
import { layoutOf, markerTransform, sends, type Covers, type MeasuredHole, type StageFacts } from "./surfaceLayout";

const hole = (view: number, over: Partial<MeasuredHole> = {}): MeasuredHole => ({
  view,
  session: view * 10,
  form: null,
  input: true,
  rect: { x: 12, y: 40, width: 800, height: 480 },
  visibility: "visible",
  staged: false,
  docked: false,
  ...over,
});

/** Nothing over the holes: no scrim, no stage. */
const BARE: Covers = { blur: 0, cut: null };

/** No stage on the page, and no gesture holding the terminals. */
const NO_STAGE: StageFacts = { box: null, held: false };

/** A tile's hole as a form of the stage's area. */
const FORM: HoleForm = { widthOf: 0.5, widthPx: -6, heightOf: 1, heightPx: -34 };

/** The layout of `holes` with nothing over them, letting no view go. */
const bare = (holes: readonly MeasuredHole[], stage: StageFacts = NO_STAGE) => layoutOf(holes, BARE, stage, []);

describe("layoutOf — the layout the page's holes make", () => {
  it("shows each visible hole at its box, listed with its terminal", () => {
    const layout = bare([hole(1), hole(2, { rect: { x: 820, y: 40, width: 400.5, height: 240 } })]);
    expect(layout.shown).toEqual([
      { view: 1, rect: { x: 12, y: 40, width: 800, height: 480 }, clip: null },
      { view: 2, rect: { x: 820, y: 40, width: 400.5, height: 240 }, clip: null },
    ]);
    expect(layout.terminals).toEqual([
      { view: 1, session: 10, form: null, input: true },
      { view: 2, session: 20, form: null, input: true },
    ]);
  });

  it("lists each terminal taking input as its hole does", () => {
    const layout = bare([hole(1, { input: false }), hole(2)]);
    expect(layout.terminals.map(({ view, input }) => [view, input])).toEqual([
      [1, false],
      [2, true],
    ]);
  });

  it("lists each terminal with its hole's form exactly as the hole has it", () => {
    const layout = bare([hole(1, { form: FORM }), hole(2)]);
    expect(layout.terminals.map(({ view, form }) => [view, form])).toEqual([
      [1, FORM],
      [2, null],
    ]);
    expect(layout.terminals[0].form).toBe(FORM);
  });

  it("lists a tile's terminal with its frame's form to the bit, and sends it so", () => {
    // A tile's hole as the frame door answers it, laid under a chrome in
    // decimal px: its numbers run to every digit an f64 has.
    const framed: HoleForm = { widthOf: 0.33333333333333337, widthPx: -9.733333333333333, heightOf: 0.5, heightPx: -52.9 };
    const layout = bare([hole(1, { form: framed })]);
    expect(layout.terminals[0].form).toBe(framed);
    // What the layout sends, read back as the terminal reads it.
    const sent: unknown = JSON.parse(JSON.stringify(layout.terminals));
    expect(sent).toEqual([{ view: 1, session: 10, form: { widthOf: 0.33333333333333337, widthPx: -9.733333333333333, heightOf: 0.5, heightPx: -52.9 }, input: true }]);
  });

  it("does not show a hole that is not visible: a hidden workspace keeps its holes' boxes", () => {
    const layout = bare([hole(1, { visibility: "hidden" }), hole(2, { visibility: "collapse" }), hole(3)]);
    expect(layout.shown.map((placed) => placed.view)).toEqual([3]);
    expect(layout.terminals.map((terminal) => terminal.view)).toEqual([3]);
  });

  it("shows a hole too small for a cell, or with no box, all the same: what it holds is the terminal's to count", () => {
    const empty = hole(1, { rect: { x: 0, y: 0, width: 0, height: 0 } });
    const sliver = hole(2, { rect: { x: 12, y: 40, width: 800, height: 15 } });
    expect(bare([empty, sliver, hole(3)]).shown.map((placed) => placed.view)).toEqual([1, 2, 3]);
    expect(bare([empty, sliver, hole(3)]).terminals.map((terminal) => terminal.view)).toEqual([1, 2, 3]);
  });

  it("carries the stage's area, its box's size — none with no stage — and whether a gesture holds the terminals", () => {
    const stage: StageFacts = { box: { x: 0, y: 36, width: 1200, height: 800 }, held: false };
    expect([bare([hole(1)], stage).stage, bare([hole(1)], stage).held]).toEqual([{ width: 1200, height: 800 }, false]);
    expect(bare([hole(1)]).stage).toBeNull();
    expect(bare([hole(1)], { ...stage, held: true }).held).toBe(true);
  });

  it("has one key for one layout, and another for any change of a box, a terminal, a form, the hold or the stage's area", () => {
    const stage: StageFacts = { box: { x: 0, y: 36, width: 1200, height: 800 }, held: false };
    const key = bare([hole(1)], stage).key;
    expect(bare([hole(1)], stage).key).toBe(key);
    // Hidden holes are no part of it, nor where the stage stands.
    expect(bare([hole(1), hole(2, { visibility: "hidden" })], stage).key).toBe(key);
    expect(bare([hole(1)], { ...stage, box: { x: 4, y: 0, width: 1200, height: 800 } }).key).toBe(key);
    expect(bare([hole(1, { rect: { x: 13, y: 40, width: 800, height: 480 } })], stage).key).not.toBe(key);
    expect(bare([hole(1, { session: 11 })], stage).key).not.toBe(key);
    expect(bare([hole(1, { input: false })], stage).key).not.toBe(key);
    expect(bare([hole(1, { form: FORM })], stage).key).not.toBe(key);
    expect(bare([hole(1, { form: { ...FORM, widthPx: -5 } })], stage).key).not.toBe(bare([hole(1, { form: FORM })], stage).key);
    expect(bare([hole(1)], { ...stage, held: true }).key).not.toBe(key);
    expect(bare([hole(1)], { ...stage, box: { x: 0, y: 36, width: 1200, height: 799 } }).key).not.toBe(key);
    expect(bare([hole(1)]).key).not.toBe(key);
    expect(bare([], stage).key).not.toBe(key);
  });

  it("carries the blur over every terminal, and a change of blur alone is a new layout", () => {
    const sharp = bare([hole(1)]);
    const blurred = layoutOf([hole(1)], { ...BARE, blur: 2 }, NO_STAGE, []);
    expect([sharp.blur, blurred.blur]).toEqual([0, 2]);
    expect(blurred.shown).toEqual(sharp.shown);
    expect(blurred.key).not.toBe(sharp.key);
    expect(layoutOf([hole(1)], { ...BARE, blur: 2 }, NO_STAGE, []).key).toBe(blurred.key);
  });

  it("cuts the dock's floor under each hole shown in the dock, and under no other", () => {
    const docked = hole(1, { rect: { x: 1185, y: 300, width: 315, height: 588 }, docked: true });
    const hidden = hole(2, { docked: true, visibility: "hidden" });
    const layout = bare([docked, hidden, hole(4)]);
    expect(layout.docked).toEqual([docked.rect]);
    // Nothing shown in the dock, the floor is whole.
    expect(bare([hidden, hole(4)]).docked).toEqual([]);
  });

  describe("under the floating dock", () => {
    // The stage, and the dock over its right 340 px.
    const covers: Covers = { blur: 0, cut: stageCut({ x: 0, y: 0, width: 1200, height: 800 }, { x: 860, y: 0, width: 340, height: 800 }) };

    it("shows the part of a hole on the stage the dock leaves, its terminal at the hole's size", () => {
      const across = hole(1, { rect: { x: 540, y: 40, width: 640, height: 352 }, staged: true });
      const layout = layoutOf([across, hole(2, { staged: true })], covers, NO_STAGE, []);
      expect(layout.shown).toEqual([
        { view: 1, rect: across.rect, clip: { x: 540, y: 40, width: 320, height: 352 } },
        { view: 2, rect: hole(2).rect, clip: null },
      ]);
      expect(layout.terminals.map(({ view }) => view)).toEqual([1, 2]);
    });

    it("does not show a hole on the stage wholly under the dock", () => {
      const under = hole(1, { rect: { x: 900, y: 40, width: 240, height: 160 }, staged: true });
      const layout = layoutOf([under, hole(2, { staged: true })], covers, NO_STAGE, []);
      expect([...layout.covered]).toEqual([1]);
      expect(layout.shown.map((placed) => placed.view)).toEqual([2]);
      expect(layout.terminals.map((terminal) => terminal.view)).toEqual([2]);
    });

    it("never cuts a hole off the stage", () => {
      const off = hole(1, { rect: { x: 900, y: 40, width: 240, height: 160 } });
      expect(layoutOf([off], covers, NO_STAGE, []).shown).toEqual([{ view: 1, rect: off.rect, clip: null }]);
    });

    it("cuts nothing while the page has no stage", () => {
      const under = hole(1, { rect: { x: 900, y: 40, width: 240, height: 160 }, staged: true });
      expect(layoutOf([under], BARE, NO_STAGE, []).shown).toEqual([{ view: 1, rect: under.rect, clip: null }]);
    });
  });
});

describe("sends — whether a frame's layout is sent", () => {
  it("sends a layout that differs from the one sent last, or lets a view go though nothing moved", () => {
    const layout = bare([hole(1)]);
    expect(sends(layout, null)).toBe(true);
    expect(sends(layout, layout.key)).toBe(false);
    expect(sends(bare([hole(1), hole(2)]), layout.key)).toBe(true);
    // A hole let go while hidden moves nothing: its layout's key is the
    // last one's, and it is sent all the same — the key holds no view let go.
    const letting = layoutOf([hole(1)], BARE, NO_STAGE, [2]);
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
