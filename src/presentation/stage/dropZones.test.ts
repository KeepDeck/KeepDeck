import { describe, expect, it } from "vitest";
import type { BoxRect } from "../../ipc/generated/arrangement/BoxRect";
import type { Frame } from "../../ipc/generated/arrangement/Frame";
import type { Lands } from "../../ipc/generated/arrangement/Lands";
import type { Target } from "../../ipc/generated/arrangement/Target";
import type { Zones } from "../../ipc/generated/arrangement/Zones";
import { dropPreview, movable, moveAim, paneAtPoint, type MoveAim, type PaneRect, type Rect } from "./dropZones";

describe("paneAtPoint", () => {
  const panes: PaneRect[] = [
    { id: "pane-1", rect: { left: 0, top: 0, right: 100, bottom: 100 } },
    { id: "pane-2", rect: { left: 100, top: 0, right: 200, bottom: 100 } },
    { id: "pane-3", rect: { left: 0, top: 100, right: 100, bottom: 200 } },
  ];
  /** Nothing over the deck — the docked dock takes a column and covers no pane. */
  const at = (x: number, y: number, blockers: Rect[] = []) =>
    paneAtPoint(x, y, { panes, blockers });

  it("returns the pane whose rect contains the point", () => {
    expect(at(150, 50)).toBe("pane-2");
    expect(at(50, 150)).toBe("pane-3");
  });

  it("treats the right/bottom edges as exclusive (the next pane owns them)", () => {
    expect(at(100, 50)).toBe("pane-2"); // x=100 is pane-2's left
    expect(at(50, 100)).toBe("pane-3"); // y=100 is pane-3's top
  });

  it("returns null for a point outside every pane", () => {
    expect(at(500, 500)).toBeNull();
    expect(at(-5, 10)).toBeNull();
  });

  describe("with chrome over the deck (a floating dock)", () => {
    // Covers the right half of pane-2 and nothing else.
    const dock: Rect = { left: 150, top: 0, right: 300, bottom: 200 };

    it("swallows a point it covers instead of passing it to the pane beneath", () => {
      // Uncovered, this point belongs to pane-2 — which is the whole bug: a
      // drop released on the dock would land in a pane the user cannot see
      // there and never aimed at.
      expect(at(160, 50)).toBe("pane-2");
      expect(at(160, 50, [dock])).toBeNull();
    });

    it("leaves the same pane reachable everywhere it is not covered", () => {
      // pane-2 spans 100..200; the dock starts at 150 and takes the rest.
      expect(at(120, 50, [dock])).toBe("pane-2");
      expect(at(149, 50, [dock])).toBe("pane-2");
      // A blocker owns its left edge, the way a pane owns its own.
      expect(at(150, 50, [dock])).toBeNull();
    });

    it("blocks by geometry, not by presence — panes it misses are untouched", () => {
      expect(at(50, 50, [dock])).toBe("pane-1");
      expect(at(50, 150, [dock])).toBe("pane-3");
    });

    it("takes the first blocker that contains the point, not the first listed", () => {
      // Several surfaces can cover the deck at once — a floating dock and a
      // plugin's full-window overlay. A point inside the SECOND one must be
      // swallowed just the same, so this cannot be written as "is anything
      // blocking?" nor as a check of the first entry only.
      const elsewhere: Rect = { left: 0, top: 400, right: 300, bottom: 500 };
      expect(at(50, 50, [elsewhere, dock])).toBe("pane-1");
      expect(at(160, 50, [elsewhere, dock])).toBeNull();
    });
  });
});

/*
 * A move's zones as the arrangement lays them on the plan's window, 1440×900
 * (its stage 1382×870, the grid's box padded 0 6 6, its gaps 6, a tile's
 * border 1 and header 28), on lead + others of five: lead (pane-1) on the
 * left, the stack — impl-1 (pane-2), impl-2 (pane-3), reviewer (pane-4),
 * analyst (pane-5) — on the right, 67×11 each. analyst is moved. The
 * numbers are the crate's (crates/arrangement/impl, zones tests): the page
 * only looks a point up on them.
 */

const NAMES: Record<string, string> = { "pane-1": "lead", "pane-2": "impl-1", "pane-3": "impl-2", "pane-4": "reviewer", "pane-5": "analyst" };
const nameOf = (paneId: string): string => NAMES[paneId];

const rect = (left: number, top: number, right: number, bottom: number): BoxRect => ({ left, top, right, bottom });

/** The target `pane` standing at `tile`, with its zones' rects as the
 * crate lays them — written out, not counted — each landing as `lands`
 * gives, else staying. */
function target(pane: string, tile: BoxRect, zones: Record<"swap" | "left" | "right" | "above" | "below", BoxRect[]>, lands: Partial<Record<keyof typeof zones, Lands>> = {}): Target {
  const how = ["swap", "left", "right", "above", "below"] as const;
  return { pane, tile, zones: how.map((h) => ({ how: h, rects: zones[h], lands: lands[h] ?? { kind: "stays" } })) };
}

/** analyst beside impl-2, on its right (fig. 8): the stack in three rows,
 * impl-2 | analyst halving the second. lead stays as it was. */
const FIG_8: Lands = {
  kind: "moves",
  tiles: [
    { pane: "pane-2", rect: rect(830.4, 0, 1376, 284), grid: { cols: 67, rows: 15 } },
    { pane: "pane-3", rect: rect(830.4, 290, 1100.2, 574), grid: { cols: 33, rows: 15 } },
    { pane: "pane-4", rect: rect(830.4, 580, 1376, 864), grid: { cols: 67, rows: 15 } },
    { pane: "pane-5", rect: rect(1106.2, 290, 1376, 574), grid: { cols: 33, rows: 15 } },
  ],
};

/** analyst trading places with lead. */
const WITH_LEAD: Lands = {
  kind: "moves",
  tiles: [
    { pane: "pane-1", rect: rect(830.4, 652.5, 1376, 864), grid: { cols: 67, rows: 11 } },
    { pane: "pane-5", rect: rect(6, 0, 824.4, 864), grid: { cols: 102, rows: 52 } },
  ],
};

const IMPL_2 = rect(830.4, 217.5, 1376, 429);

/** Tiles on the frame by pane alone: where they lie is the zones'. */
function frameOf(...panes: string[]): Frame {
  const edge = { line: 0, px: 0 };
  return {
    across: [],
    down: [],
    tiles: panes.map((pane) => ({ pane, left: edge, right: edge, top: edge, bottom: edge, hole: { widthOf: 0, widthPx: 0, heightOf: 0, heightPx: 0 } })),
    dividers: [],
    corners: [],
    tray: false,
  };
}

function zonesWith(impl2: Partial<Record<"swap" | "left" | "right" | "above" | "below", Lands>> = { right: FIG_8 }): Zones {
  return {
    frame: frameOf("pane-1", "pane-2", "pane-3", "pane-4", "pane-5"),
    source: "pane-5",
    sourceTile: rect(830.4, 652.5, 1376, 864),
    targets: [
      target(
        "pane-1",
        rect(6, 0, 824.4, 864),
        {
          swap: [rect(6, 0, 824.4, 29), rect(39, 61, 791.4, 831)],
          left: [rect(6, 29, 39, 864)],
          right: [rect(791.4, 29, 824.4, 864)],
          above: [rect(39, 29, 791.4, 61)],
          below: [rect(39, 831, 791.4, 864)],
        },
        { swap: WITH_LEAD },
      ),
      target("pane-2", rect(830.4, 0, 1376, 211.5), {
        swap: [rect(830.4, 0, 1376, 29), rect(863.4, 61, 1343, 178.5)],
        left: [rect(830.4, 29, 863.4, 211.5)],
        right: [rect(1343, 29, 1376, 211.5)],
        above: [rect(863.4, 29, 1343, 61)],
        below: [rect(863.4, 178.5, 1343, 211.5)],
      }),
      target(
        "pane-3",
        IMPL_2,
        {
          swap: [rect(830.4, 217.5, 1376, 246.5), rect(863.4, 278.5, 1343, 396)],
          left: [rect(830.4, 246.5, 863.4, 429)],
          right: [rect(1343, 246.5, 1376, 429)],
          above: [rect(863.4, 246.5, 1343, 278.5)],
          below: [rect(863.4, 396, 1343, 429)],
        },
        impl2,
      ),
      target("pane-4", rect(830.4, 435, 1376, 646.5), {
        swap: [rect(830.4, 435, 1376, 464), rect(863.4, 496, 1343, 613.5)],
        left: [rect(830.4, 464, 863.4, 646.5)],
        right: [rect(1343, 464, 1376, 646.5)],
        above: [rect(863.4, 464, 1343, 496)],
        below: [rect(863.4, 613.5, 1343, 646.5)],
      }),
    ],
  };
}

/** Where `.deck__grid` starts in the viewport: past the strip, under the
 * bar. */
const BOX = { left: 58, top: 30 };

describe("moveAim", () => {
  const zones = zonesWith();
  /** The aim at (`x`, `y`) of the grid's box, the point given in the
   * viewport as the cursor is. */
  const at = (x: number, y: number, blockers: Rect[] = [], of: Zones = zones) =>
    moveAim(of, { x: x + BOX.left, y: y + BOX.top }, BOX, blockers);
  const aimed = (x: number, y: number) => {
    const aim = at(x, y);
    return aim && { target: aim.target, how: aim.how };
  };

  it("aims the header and the centre of a tile at a swap with it", () => {
    expect(aimed(1000, 230)).toEqual({ target: "pane-3", how: "swap" });
    expect(aimed(1100, 330)).toEqual({ target: "pane-3", how: "swap" });
    expect(aimed(400, 400)).toEqual({ target: "pane-1", how: "swap" });
  });

  it("aims each strip along the hole at standing beside the tile on its side", () => {
    expect(aimed(845, 300)).toEqual({ target: "pane-3", how: "left" });
    expect(aimed(1360, 300)).toEqual({ target: "pane-3", how: "right" });
    expect(aimed(1100, 260)).toEqual({ target: "pane-3", how: "above" });
    expect(aimed(1100, 410)).toEqual({ target: "pane-3", how: "below" });
  });

  it("gives a line between two zones to the zone that starts on it", () => {
    // The centre's right edge is the right strip's left; the header's
    // bottom is the strips' top.
    expect(aimed(1343, 330)).toEqual({ target: "pane-3", how: "right" });
    expect(aimed(1342.9, 330)).toEqual({ target: "pane-3", how: "swap" });
    expect(aimed(1100, 246.5)).toEqual({ target: "pane-3", how: "above" });
  });

  it("aims the tile's border, where its hole has not begun, at its strip", () => {
    // 830.6 is inside impl-2's tile, on its border: drawn, so aimed at.
    expect(aimed(830.6, 300)).toEqual({ target: "pane-3", how: "left" });
  });

  it("aims a gap between tiles at nothing, though the frame's line runs through it", () => {
    // lead ends at 824.4 and the stack starts at 830.4: 827 is the gap
    // drawn between them.
    expect(at(827, 300)).toBeNull();
    // impl-2 ends at 429, reviewer starts at 435.
    expect(at(1100, 432)).toBeNull();
  });

  it("aims the grid's padding at nothing", () => {
    expect(at(400, 867)).toBeNull();
    expect(at(1379, 300)).toBeNull();
    expect(at(3, 400)).toBeNull();
  });

  it("aims the tile moved at nothing", () => {
    expect(at(1100, 700)).toBeNull();
    expect(at(1000, 660)).toBeNull();
  });

  it("aims a point off the grid's box at nothing — the tray, the bar, the strip", () => {
    expect(moveAim(zones, { x: 400, y: 10 }, BOX, [])).toBeNull();
    expect(moveAim(zones, { x: 20, y: 400 }, BOX, [])).toBeNull();
    expect(moveAim(zones, { x: 400, y: 30 + 880 }, BOX, [])).toBeNull();
  });

  it("looks the point up in the box, from where the box starts in the viewport", () => {
    // The same cursor: on impl-2's left strip with the box at the
    // viewport's corner, on lead's right strip with the box where it is.
    expect(moveAim(zones, { x: 860, y: 300 }, { left: 0, top: 0 }, [])).toMatchObject({ target: "pane-3", how: "left" });
    expect(moveAim(zones, { x: 860, y: 300 }, BOX, [])).toMatchObject({ target: "pane-1", how: "right" });
  });

  it("aims a point a surface covers at nothing, whatever zone lies under it", () => {
    // A floating dock over impl-2's centre, in the viewport.
    const dock: Rect = { left: 1050 + BOX.left, top: 300 + BOX.top, right: 1400 + BOX.left, bottom: 600 + BOX.top };
    expect(at(1100, 330, [dock])).toBeNull();
    // Where it does not cover, the zones are aimed at as ever.
    expect(at(1000, 330, [dock])?.how).toBe("swap");
  });

  it("carries what a release there lands, as the zone says", () => {
    expect(at(1360, 300)?.lands).toBe(FIG_8);
    expect(at(1100, 410)?.lands).toEqual({ kind: "stays" });
    const tight = zonesWith({ right: { kind: "noRoom" } });
    expect(at(1360, 300, [], tight)).toEqual<MoveAim>({ target: "pane-3", how: "right", lands: { kind: "noRoom" } });
  });
});

describe("movable", () => {
  it("lets a tile on the stage be moved while another stands beside it", () => {
    expect(movable(frameOf("pane-1", "pane-2"), "pane-2")).toBe(true);
  });

  it("does not let a member off the tiles be moved", () => {
    expect(movable(frameOf("pane-1", "pane-2"), "pane-3")).toBe(false);
  });

  it("does not let a tile alone on the stage be moved — maximized, or a team of one", () => {
    expect(movable(frameOf("pane-1"), "pane-1")).toBe(false);
  });
});

describe("dropPreview", () => {
  const zones = zonesWith({ right: FIG_8, left: { kind: "noRoom" } });
  const aim = (how: MoveAim["how"], lands: Lands, targetPane = "pane-3"): MoveAim => ({ target: targetPane, how, lands });

  it("dims the tile moved and draws nothing else with no aim", () => {
    expect(dropPreview(zones, null, nameOf)).toEqual({ dim: rect(830.4, 652.5, 1376, 864), outlines: [], noRoom: null });
  });

  it("dims the tile moved and draws nothing else where a release stays", () => {
    expect(dropPreview(zones, aim("below", { kind: "stays" }), nameOf)).toEqual({ dim: zones.sourceTile, outlines: [], noRoom: null });
  });

  it("outlines each tile a release lays anew where it lands, named with the grid it holds there, the moved one marked", () => {
    const view = dropPreview(zones, aim("right", FIG_8), nameOf);
    expect(view.dim).toEqual(zones.sourceTile);
    expect(view.noRoom).toBeNull();
    expect(view.outlines).toEqual([
      { key: "pane-2", rect: rect(830.4, 0, 1376, 284), text: "impl-1 67×15", source: false },
      { key: "pane-3", rect: rect(830.4, 290, 1100.2, 574), text: "impl-2 33×15", source: false },
      { key: "pane-4", rect: rect(830.4, 580, 1376, 864), text: "reviewer 67×15", source: false },
      { key: "pane-5", rect: rect(1106.2, 290, 1376, 574), text: "analyst 33×15", source: true },
    ]);
  });

  it("outlines both tiles a swap trades", () => {
    expect(dropPreview(zones, aim("swap", WITH_LEAD, "pane-1"), nameOf).outlines.map((outline) => outline.text)).toEqual([
      "lead 67×11",
      "analyst 102×52",
    ]);
  });

  it("marks the target a release has no room on, and outlines nothing", () => {
    expect(dropPreview(zones, aim("left", { kind: "noRoom" }), nameOf)).toEqual({
      dim: zones.sourceTile,
      outlines: [],
      noRoom: { rect: IMPL_2, text: "No room" },
    });
  });
});
