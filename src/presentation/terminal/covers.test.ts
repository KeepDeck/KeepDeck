import { describe, expect, it } from "vitest";
import { blurOf, holeCut, stageCut } from "./covers";

/** A scrim shown — it has a box — that computes `filters`. */
const shown = (...filters: string[]) => ({ boxes: 1, filters });

describe("blurOf — the blur the terminals show under the scrims", () => {
  it("is sharp while no scrim shows", () => {
    expect(blurOf([])).toBe(0);
  });

  it("is the radius the one scrim shown blurs the page by", () => {
    // Each scrim computes both its declarations, the same.
    expect(blurOf([shown("blur(2px)", "blur(2px)")])).toBe(2);
    expect(blurOf([shown("blur(0.5px)")])).toBe(0.5);
    // Among other filters, and in a WebKit that computes no standard one.
    expect(blurOf([shown("saturate(1.2) blur(3px)", "")])).toBe(3);
  });

  it("is the largest radius of two scrims shown: one radius for every terminal", () => {
    expect(blurOf([shown("blur(2px)"), shown("blur(6px)")])).toBe(6);
    expect(blurOf([shown("blur(6px)"), shown("blur(2px)")])).toBe(6);
  });

  it("reads a scrim that blurs by no length as no blur", () => {
    expect(blurOf([shown("none")])).toBe(0);
    expect(blurOf([shown("")])).toBe(0);
    expect(blurOf([shown("blur(var(--kd-scrim-blur))")])).toBe(0);
    expect(blurOf([shown("saturate(2)")])).toBe(0);
    expect(blurOf([shown("none", "blur(3px)")])).toBe(3);
  });

  it("counts no scrim with no box — a peek in a hidden overlay shows nothing, and blurs nothing", () => {
    expect(blurOf([{ boxes: 0, filters: ["blur(2px)", "blur(2px)"] }])).toBe(0);
    // Beside a scrim shown, only the shown one's radius counts.
    expect(blurOf([{ boxes: 0, filters: ["blur(6px)"] }, shown("blur(2px)")])).toBe(2);
    // A box split over lines is a box all the same.
    expect(blurOf([{ boxes: 2, filters: ["blur(2px)"] }])).toBe(2);
  });
});

/** A stage right of the strip, under the bar, and the dock's border box
 * over its right 340 px, as `.dock--floating` lays it. */
const STAGE = { x: 220, y: 44, width: 1292, height: 856 };
const DOCK = { x: 1172, y: 44, width: 340, height: 856 };

describe("stageCut — what the floating dock leaves of the stage", () => {
  it("cuts nothing while no dock floats", () => {
    expect(stageCut(STAGE, null)).toEqual({ shows: STAGE, clipPath: "" });
  });

  it("cuts the stage at the dock's left edge, by what the dock covers of its width", () => {
    expect(stageCut(STAGE, DOCK)).toEqual({ shows: { x: 220, y: 44, width: 952, height: 856 }, clipPath: "inset(0px 340px 0px 0px)" });
  });

  it("cuts nothing for a dock box that covers none of the stage", () => {
    // A dock with no box, and one beside the stage, not over it.
    expect(stageCut(STAGE, { x: 0, y: 0, width: 0, height: 0 }).clipPath).toBe("");
    expect(stageCut(STAGE, { x: 1512, y: 44, width: 340, height: 856 }).clipPath).toBe("");
  });

  it("cuts all of the stage under a dock wider than it", () => {
    expect(stageCut(STAGE, { x: 100, y: 44, width: 1500, height: 856 })).toEqual({ shows: { ...STAGE, width: 0 }, clipPath: "inset(0px 1292px 0px 0px)" });
  });
});

describe("holeCut — what a hole on the stage shows of itself", () => {
  const cut = stageCut(STAGE, DOCK);

  it("shows all of a hole the dock leaves whole, and all of every hole while no dock floats", () => {
    expect(holeCut({ x: 226, y: 44, width: 640, height: 400 }, cut)).toBeNull();
    // Up to the dock's very edge.
    expect(holeCut({ x: 532, y: 44, width: 640, height: 400 }, cut)).toBeNull();
    expect(holeCut({ x: 1180, y: 44, width: 320, height: 400 }, stageCut(STAGE, null))).toBeNull();
  });

  it("shows the part of a hole the dock leaves", () => {
    expect(holeCut({ x: 872, y: 450, width: 634, height: 400 }, cut)).toEqual({ x: 872, y: 450, width: 300, height: 400 });
  });

  it("shows none of a hole wholly under the dock", () => {
    expect(holeCut({ x: 1180, y: 44, width: 320, height: 400 }, cut)).toBe("hidden");
    // From the dock's very edge on.
    expect(holeCut({ x: 1172, y: 44, width: 320, height: 400 }, cut)).toBe("hidden");
  });
});
