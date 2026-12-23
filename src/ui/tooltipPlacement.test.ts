// @vitest-environment happy-dom
import { describe, expect, it } from "vitest";
import { calculateTooltipPosition, hasGone } from "./tooltipPlacement";

const anchor = {
  top: 40,
  bottom: 66,
  left: 40,
};

describe("calculateTooltipPosition", () => {
  it("places normal content below when there is no room above", () => {
    expect(
      calculateTooltipPosition({
        anchorRect: anchor,
        tooltipWidth: 200,
        tooltipHeight: 50,
        viewportWidth: 500,
        viewportHeight: 300,
      }),
    ).toEqual({ top: 72, left: 40, maxHeight: 284 });
  });

  it("caps pathological content and keeps the whole layer inside the viewport", () => {
    expect(
      calculateTooltipPosition({
        anchorRect: anchor,
        tooltipWidth: 900,
        tooltipHeight: 1000,
        viewportWidth: 400,
        viewportHeight: 120,
      }),
    ).toEqual({ top: 8, left: 8, maxHeight: 104 });
  });

  it("prefers above once the MEASURED height fits", () => {
    expect(
      calculateTooltipPosition({
        anchorRect: { ...anchor, top: 200, bottom: 226 },
        tooltipWidth: 200,
        tooltipHeight: 50,
        viewportWidth: 500,
        viewportHeight: 300,
      }),
    ).toEqual({ top: 144, left: 40, maxHeight: 284 });
  });

  it("centers on the anchor and clamps at the viewport edges", () => {
    expect(
      calculateTooltipPosition({
        anchorRect: { top: 200, bottom: 226, left: 40, right: 140 },
        tooltipWidth: 100,
        tooltipHeight: 40,
        viewportWidth: 500,
        viewportHeight: 300,
        align: "center",
      }),
    ).toEqual({ top: 154, left: 40, maxHeight: 284 });
    // The same card near the LEFT edge cannot leave the viewport.
    expect(
      calculateTooltipPosition({
        anchorRect: { top: 200, bottom: 226, left: 4, right: 24 },
        tooltipWidth: 100,
        tooltipHeight: 40,
        viewportWidth: 500,
        viewportHeight: 300,
        align: "center",
      }).left,
    ).toBe(8);
  });

  it("lands on whole pixels — half-pixel layers blur their text", () => {
    // Center 90.5 minus half of 100 is 40.5: the rule must round it.
    expect(
      calculateTooltipPosition({
        anchorRect: { top: 200, bottom: 226, left: 40, right: 141 },
        tooltipWidth: 100,
        tooltipHeight: 41,
        viewportWidth: 500,
        viewportHeight: 300,
        align: "center",
      }),
    ).toEqual({ top: 153, left: 41, maxHeight: 284 });
  });

  it("stands beside the panel it is given, level with the anchor and inside the window; with no room there, above as any other", () => {
    const at = (left: number, top: number) =>
      calculateTooltipPosition({
        anchorRect: { top, bottom: top + 26, left: left + 20, right: left + 220 },
        tooltipWidth: 200,
        tooltipHeight: 100,
        viewportWidth: 1000,
        viewportHeight: 500,
        beside: { left },
      });
    expect(at(600, 200)).toMatchObject({ left: 394, top: 200 });
    expect(at(600, 470)).toMatchObject({ left: 394, top: 392 });
    expect(at(600, 2)).toMatchObject({ left: 394, top: 8 });
    // 8 of margin, 200 of the layer and 6 between: 214 is the least.
    expect(at(214, 200).left).toBe(8);
    expect(at(213, 200)).toMatchObject({ left: 233, top: 94 });
  });

  it("keeps one that scrolls off its anchor, as high as the room on its side: above where it fits, below, else where there is more", () => {
    const at = (top: number, tooltipHeight: number) =>
      calculateTooltipPosition({ anchorRect: { top, bottom: top + 20, left: 100, right: 200 }, tooltipWidth: 200, tooltipHeight, viewportWidth: 800, viewportHeight: 600, scrolls: true });
    expect(at(300, 100)).toMatchObject({ top: 194, maxHeight: 286 });
    expect(at(60, 100)).toMatchObject({ top: 86, maxHeight: 506 });
    // On neither side whole: as high as the roomier one, which it stays at once measured so.
    for (const height of [900, 506]) expect(at(60, height)).toMatchObject({ top: 86, maxHeight: 506 });
    for (const height of [900, 486]) expect(at(500, height)).toMatchObject({ top: 8, maxHeight: 486 });
  });
});

describe("hasGone", () => {
  it("is of an anchor moved clear of its place or hidden, not of one that shifts in its line", () => {
    const was = new DOMRect(400, 60, 100, 20);
    expect([new DOMRect(340, 60, 100, 20), was].map((now) => hasGone(was, now))).toEqual([false, false]);
    expect([new DOMRect(700, 60, 100, 20), new DOMRect(400, 350, 100, 20), new DOMRect(0, 60, 100, 20), new DOMRect(400, 0, 100, 20), new DOMRect(0, 0, 0, 0)].map((now) => hasGone(was, now))).toEqual([true, true, true, true, true]);
  });
});
