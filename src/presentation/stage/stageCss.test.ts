import { describe, expect, it } from "vitest";
import type { Between } from "../../ipc/generated/arrangement/Between";
import type { CornerTrack } from "../../ipc/generated/arrangement/CornerTrack";
import type { Divider } from "../../ipc/generated/arrangement/Divider";
import type { Frame } from "../../ipc/generated/arrangement/Frame";
import type { FrameAsk } from "../../ipc/generated/arrangement/FrameAsk";
import type { InnerDivider } from "../../ipc/generated/arrangement/InnerDivider";
import type { InnerEdge } from "../../ipc/generated/arrangement/InnerEdge";
import type { Line } from "../../ipc/generated/arrangement/Line";
import type { Rider } from "../../ipc/generated/arrangement/Rider";
import type { Tile } from "../../ipc/generated/arrangement/Tile";
import type { Track } from "../../ipc/generated/arrangement/Track";
import type { Way } from "../../ipc/generated/arrangement/Way";
import {
  boundaryStyle,
  cornerMembers,
  cornerOwn,
  cornerNearest,
  cornerPlaces,
  cornerRidden,
  dividerStyle,
  gestureLine,
  lineAxis,
  OFF_GRID,
  placesOf,
  riddenFrame,
  tileStyle,
  type RiddenFrame,
} from "./stageCss";
import { cssPx } from "./stageCss.test-support";

/**
 * Three members in rows of two and one, as the arrangement lays them under a
 * gap of 6 and a padding of 0/6/6/6: one boundary across the first row, at
 * half the width less 3, and one down, at half the height less 6. In a box
 * of 742×470 the tiles are [6,0,362,229], [374,0,362,229] and
 * [6,235,730,229]. Each hole is its tile inside a border of 1 and under a
 * header of 28.
 */
const three: Frame = {
  across: [
    { of: 0, px: 0 },
    { of: 1, px: 0 },
    { of: 0.5, px: -3 },
  ],
  down: [
    { of: 0, px: 0 },
    { of: 1, px: 0 },
    { of: 0.5, px: -6 },
  ],
  tiles: [
    {
      pane: "pane-1",
      left: { line: 0, px: 6 },
      right: { line: 2, px: 0 },
      top: { line: 0, px: 0 },
      bottom: { line: 2, px: 0 },
      hole: { widthOf: 0.5, widthPx: -11, heightOf: 0.5, heightPx: -36 },
    },
    {
      pane: "pane-2",
      left: { line: 2, px: 6 },
      right: { line: 1, px: -6 },
      top: { line: 0, px: 0 },
      bottom: { line: 2, px: 0 },
      hole: { widthOf: 0.5, widthPx: -11, heightOf: 0.5, heightPx: -36 },
    },
    {
      pane: "pane-3",
      left: { line: 0, px: 6 },
      right: { line: 1, px: -6 },
      top: { line: 2, px: 6 },
      bottom: { line: 1, px: -6 },
      hole: { widthOf: 1, widthPx: -14, heightOf: 0.5, heightPx: -36 },
    },
  ],
  // As the even grid's tree splits them: the rows (pane-2 last of the
  // first, pane-3 first of the second), then the first row's two tiles.
  dividers: [
    { between: { before: "pane-2", after: "pane-3" }, axis: "down", line: 2, from: { line: 0, px: 6 }, to: { line: 1, px: -6 } },
    { between: { before: "pane-1", after: "pane-2" }, axis: "across", line: 2, from: { line: 0, px: 0 }, to: { line: 2, px: 0 } },
  ],
  // The first row's boundary ends on the rows': a T.
  corners: [{ across: [{ before: "pane-1", after: "pane-2" }], down: [{ before: "pane-2", after: "pane-3" }] }],
  tray: false,
};

/** A frame giving `panes` a tile each, every edge on the box's own lines
 * and every hole the stage's whole area — who is on a tile is all a place
 * reads of it. */
const tiled = (panes: readonly string[]): Frame => ({
  across: three.across.slice(0, 2),
  down: three.down.slice(0, 2),
  tiles: panes.map((pane) => ({
    pane,
    left: { line: 0, px: 0 },
    right: { line: 1, px: 0 },
    top: { line: 0, px: 0 },
    bottom: { line: 1, px: 0 },
    hole: { widthOf: 1, widthPx: 0, heightOf: 1, heightPx: 0 },
  })),
  dividers: [],
  corners: [],
  tray: false,
});

const ask = (members: string[], hidden: string[] = [], maximized: string | null = null): FrameAsk => ({
  team: "team-1",
  members,
  view: { hidden, maximized },
});

/** The grid's custom properties, by name. */
type Lines = Readonly<Record<string, string | undefined>>;

/** One side of a tile's style as CSS resolves it in a box `size` px long,
 * each line read off the grid's own properties. */
const sideAt = (side: string, lines: Lines, size: number): number => cssPx(side, (name) => lines[name], size);

/** `tile`'s box, [x, y, width, height], in a box of `width`×`height`. */
const boxAt = (frame: Frame, tile: Tile, width: number, height: number) => {
  const lines = boundaryStyle(frame);
  const style = tileStyle(tile);
  return [
    sideAt(style.left, lines, width),
    sideAt(style.top, lines, height),
    sideAt(style.width, lines, width),
    sideAt(style.height, lines, height),
  ];
};

describe("boundaryStyle", () => {
  it("holds every line of the frame in a property of its own, its numbers as the frame gives them", () => {
    expect(boundaryStyle(three)).toEqual({
      "--kd-x0": "calc(0 * 100% + 0px)",
      "--kd-x1": "calc(1 * 100% + 0px)",
      "--kd-x2": "calc(0.5 * 100% + -3px)",
      "--kd-y0": "calc(0 * 100% + 0px)",
      "--kd-y1": "calc(1 * 100% + 0px)",
      "--kd-y2": "calc(0.5 * 100% + -6px)",
    });
    const third: Frame = { ...three, across: [...three.across, { of: 1 / 3, px: 2 / 3 }] };
    expect(boundaryStyle(third)["--kd-x3"]).toBe(`calc(${String(1 / 3)} * 100% + ${String(2 / 3)}px)`);
  });
});

describe("tileStyle", () => {
  it("reads each side of a tile off the lines of its own edges", () => {
    expect(tileStyle(three.tiles[1])).toEqual({
      left: "calc(var(--kd-x2) + 6px)",
      top: "calc(var(--kd-y0) + 0px)",
      width: "calc(var(--kd-x1) + -6px - var(--kd-x2) - 6px)",
      height: "calc(var(--kd-y2) + 0px - var(--kd-y0) - 0px)",
    });
    expect(tileStyle(three.tiles[2]).top).toBe("calc(var(--kd-y2) + 6px)");
  });

  it("lands every tile where its frame puts it, whatever the box", () => {
    expect(three.tiles.map((tile) => boxAt(three, tile, 742, 470))).toEqual([
      [6, 0, 362, 229],
      [374, 0, 362, 229],
      [6, 235, 730, 229],
    ]);
    // The same style in a wider box: only the box changed.
    expect(three.tiles.map((tile) => boxAt(three, tile, 1382, 870))).toEqual([
      [6, 0, 682, 429],
      [694, 0, 682, 429],
      [6, 435, 1370, 429],
    ]);
  });
});

describe("placesOf", () => {
  it("stands a member with a tile on it, and hides one without", () => {
    const places = placesOf({ ask: ask(["pane-1", "pane-2", "pane-3"], ["pane-2"]), frame: tiled(["pane-1", "pane-3"]) }, true);
    expect(places.get("pane-1")).toEqual({
      style: tileStyle(tiled(["pane-1"]).tiles[0]),
      form: tiled(["pane-1"]).tiles[0].hole,
      visible: true,
      hidden: false,
      focused: false,
      solo: false,
      fullBleed: false,
    });
    expect(places.get("pane-3")?.visible).toBe(true);
    expect(places.get("pane-2")).toEqual(OFF_GRID);
    expect(OFF_GRID).toMatchObject({ style: null, form: null, visible: false, hidden: true });
  });

  it("gives each member on a tile its tile's hole's form, the very one the frame gives, and one off the grid none", () => {
    const places = placesOf({ ask: ask(["pane-1", "pane-2", "pane-3", "pane-4"], ["pane-4"]), frame: three }, true);
    three.tiles.forEach((tile) => expect(places.get(tile.pane)?.form).toBe(tile.hole));
    expect(places.get("pane-4")?.form).toBeNull();
  });

  it("keeps a background workspace's tiles in place, not on screen", () => {
    const places = placesOf({ ask: ask(["pane-1", "pane-2"]), frame: tiled(["pane-1", "pane-2"]) }, false);
    for (const pane of ["pane-1", "pane-2"]) {
      expect(places.get(pane)).toMatchObject({ visible: false, hidden: false });
      expect(places.get(pane)?.style).not.toBeNull();
    }
  });

  it("shows a maximized member alone and full-bleed, with the others behind it still on the grid", () => {
    const places = placesOf({ ask: ask(["pane-1", "pane-2", "pane-3"], [], "pane-2"), frame: tiled(["pane-2"]) }, true);
    expect(places.get("pane-2")).toMatchObject({ visible: true, hidden: false, focused: true, solo: false, fullBleed: true });
    expect(places.get("pane-1")).toEqual(OFF_GRID);
    expect(places.get("pane-3")).toEqual(OFF_GRID);
  });

  it("makes the one member left on the grid solo and full-bleed, and two neither", () => {
    const one = placesOf({ ask: ask(["pane-1", "pane-2"], ["pane-2"]), frame: tiled(["pane-1"]) }, true);
    expect(one.get("pane-1")).toMatchObject({ focused: false, solo: true, fullBleed: true });
    const two = placesOf({ ask: ask(["pane-1", "pane-2"]), frame: tiled(["pane-1", "pane-2"]) }, true);
    expect(two.get("pane-1")).toMatchObject({ solo: false, fullBleed: false });
  });

  it("places no pane of another team, and none of a workspace with no frame", () => {
    const places = placesOf({ ask: ask(["pane-1"]), frame: tiled(["pane-1"]) }, true);
    expect(places.has("pane-9")).toBe(false);
    expect(placesOf(null, true).size).toBe(0);
  });
});

/** A hole no test here reads: a tile's place is all these read of it. */
const HOLE = { widthOf: 0.5, widthPx: -11, heightOf: 0.5, heightPx: -36 };

/**
 * Four members in two rows of two, as the even grid lays them under the
 * same gap and padding as `three`: both rows' boundaries across on the one
 * line x2 — the frame lays a line once — and the rows' on y2. In a box of
 * 742×470 the tiles are [6,0,362,229], [374,0,362,229], [6,235,362,229] and
 * [374,235,362,229].
 */
const square: Frame = {
  across: three.across,
  down: three.down,
  tiles: [
    { pane: "a", left: { line: 0, px: 6 }, right: { line: 2, px: 0 }, top: { line: 0, px: 0 }, bottom: { line: 2, px: 0 }, hole: HOLE },
    { pane: "b", left: { line: 2, px: 6 }, right: { line: 1, px: -6 }, top: { line: 0, px: 0 }, bottom: { line: 2, px: 0 }, hole: HOLE },
    { pane: "c", left: { line: 0, px: 6 }, right: { line: 2, px: 0 }, top: { line: 2, px: 6 }, bottom: { line: 1, px: -6 }, hole: HOLE },
    { pane: "d", left: { line: 2, px: 6 }, right: { line: 1, px: -6 }, top: { line: 2, px: 6 }, bottom: { line: 1, px: -6 }, hole: HOLE },
  ],
  dividers: [
    { between: { before: "b", after: "c" }, axis: "down", line: 2, from: { line: 0, px: 6 }, to: { line: 1, px: -6 } },
    { between: { before: "a", after: "b" }, axis: "across", line: 2, from: { line: 0, px: 0 }, to: { line: 2, px: 0 } },
    { between: { before: "c", after: "d" }, axis: "across", line: 2, from: { line: 2, px: 6 }, to: { line: 1, px: -6 } },
  ],
  // Both rows' boundaries end on the rows' from either side: a cross.
  corners: [
    {
      across: [
        { before: "a", after: "b" },
        { before: "c", after: "d" },
      ],
      down: [{ before: "b", after: "c" }],
    },
  ],
  tray: false,
};

/** A way no test here reads: a gesture's CSS reads only what moves. */
const WAY: Way = { pieces: [{ from: 0, at: 0, rate: 1 }], stop: null, least: 100, past: 124, side: [], holders: [], equal: [] };

/** The track of a divider on `axis`'s `line`, the edges of `riders` and the
 * dividers between `moving` riding it, and the edges of `inner` and the
 * dividers of `innerDividers` going their share of its way. */
const trackOf = (
  axis: Track["axis"],
  line: Line,
  riders: Rider[],
  moving: Between[],
  inner: InnerEdge[] = [],
  innerDividers: InnerDivider[] = [],
): Track => ({
  rev: 1,
  axis,
  line,
  riders,
  inner,
  innerDividers,
  moving,
  before: WAY,
  after: WAY,
  grids: [],
});

/** a|b pressed with ⌥: only the first row's boundary moves. */
const alone = trackOf(
  "across",
  three.across[2],
  [
    { pane: "a", edge: "right" },
    { pane: "b", edge: "left" },
  ],
  [{ before: "a", after: "b" }],
);

/** a|b pressed: c|d's boundary is the same line, and moves with it. */
const linked = trackOf(
  "across",
  three.across[2],
  [
    { pane: "a", edge: "right" },
    { pane: "b", edge: "left" },
    { pane: "c", edge: "right" },
    { pane: "d", edge: "left" },
  ],
  [
    { before: "a", after: "b" },
    { before: "c", after: "d" },
  ],
);

/** The rows of `three` pressed apart: the first row's bottoms and pane-3's
 * top ride. */
const rows = trackOf(
  "down",
  three.down[2],
  [
    { pane: "pane-1", edge: "bottom" },
    { pane: "pane-2", edge: "bottom" },
    { pane: "pane-3", edge: "top" },
  ],
  [{ before: "pane-2", after: "pane-3" }],
);

/** Each tile of the frame `riddenFrame` made, [x, y, width, height], in a
 * box of `width`×`height`, with the gesture's line `by` px from the press —
 * the lines riding it by a share of its way, as they ride. */
const riddenAt = ({ frame: ridden, rides }: RiddenFrame, track: Track, by: number, width: number, height: number) => {
  const line = gestureLine(ridden, track, by);
  const lines: Lines = { ...boundaryStyle(ridden, rides), [line.name]: line.value };
  return ridden.tiles.map((tile) => {
    const style = tileStyle(tile);
    return [sideAt(style.left, lines, width), sideAt(style.top, lines, height), sideAt(style.width, lines, width), sideAt(style.height, lines, height)];
  });
};

/**
 * Three members stacked, as the arrangement lays a split down of a split
 * down — a and b — over c, under the same gap and padding as `three`: the
 * boundary between the two parts on y2, at half the height less 6, and the
 * one between a and b on y3, half way down the first part. In a box of
 * 742×470 the tiles are [6,0,730,111.5], [6,117.5,730,111.5] and
 * [6,235,730,229].
 */
const stack: Frame = {
  across: three.across.slice(0, 2),
  down: [...three.down, { of: 0.25, px: -6 }],
  tiles: [
    { pane: "a", left: { line: 0, px: 6 }, right: { line: 1, px: -6 }, top: { line: 0, px: 0 }, bottom: { line: 3, px: 0 }, hole: HOLE },
    { pane: "b", left: { line: 0, px: 6 }, right: { line: 1, px: -6 }, top: { line: 3, px: 6 }, bottom: { line: 2, px: 0 }, hole: HOLE },
    { pane: "c", left: { line: 0, px: 6 }, right: { line: 1, px: -6 }, top: { line: 2, px: 6 }, bottom: { line: 1, px: -6 }, hole: HOLE },
  ],
  dividers: [
    { between: { before: "b", after: "c" }, axis: "down", line: 2, from: { line: 0, px: 6 }, to: { line: 1, px: -6 } },
    { between: { before: "a", after: "b" }, axis: "down", line: 3, from: { line: 0, px: 6 }, to: { line: 1, px: -6 } },
  ],
  corners: [],
  tray: false,
};

/** The stack's parts pressed apart: b's bottom and c's top ride the line,
 * and the line between a and b — its divider too — goes half its way. */
const stacked = trackOf(
  "down",
  stack.down[2],
  [
    { pane: "b", edge: "bottom" },
    { pane: "c", edge: "top" },
  ],
  [{ before: "b", after: "c" }],
  [
    { pane: "a", edge: "bottom", share: 0.5 },
    { pane: "b", edge: "top", share: 0.5 },
  ],
  [{ between: { before: "a", after: "b" }, share: 0.5 }],
);

describe("dividerStyle", () => {
  it("reads a handle off its line and the edges it spans on the other axis's lines", () => {
    expect(dividerStyle(three.dividers[1])).toEqual({
      left: "calc(var(--kd-x2) + 0px)",
      top: "calc(var(--kd-y0) + 0px)",
      height: "calc(var(--kd-y2) + 0px - var(--kd-y0) - 0px)",
    });
    expect(dividerStyle(three.dividers[0])).toEqual({
      left: "calc(var(--kd-x0) + 6px)",
      top: "calc(var(--kd-y2) + 0px)",
      width: "calc(var(--kd-x1) + -6px - var(--kd-x0) - 6px)",
    });
  });

  it("stands each handle where the gap it is in starts, along the tiles it stands between, whatever the box", () => {
    const at = (divider: Divider, width: number, height: number) => {
      const lines = boundaryStyle(three);
      const style = dividerStyle(divider);
      return [
        sideAt(style.left, lines, width),
        sideAt(style.top, lines, height),
        style.width === undefined ? null : sideAt(style.width, lines, width),
        style.height === undefined ? null : sideAt(style.height, lines, height),
      ];
    };
    // pane-1 ends at 368 and pane-2 starts at 374, both 229 high; the
    // first row ends at 229 and pane-3, 730 wide from 6, starts at 235.
    expect(at(three.dividers[1], 742, 470)).toEqual([368, 0, null, 229]);
    expect(at(three.dividers[0], 742, 470)).toEqual([6, 229, 730, null]);
    expect(at(three.dividers[1], 1382, 870)).toEqual([688, 0, null, 429]);
  });
});

describe("lineAxis", () => {
  it("lays a split across on the lines across the box, x, and one down on those down it, y", () => {
    expect(lineAxis("across")).toBe("x");
    expect(lineAxis("down")).toBe("y");
  });
});

describe("riddenFrame", () => {
  it("lays the track's line as one more on its axis, the other axis's lines as they were", () => {
    const ridden = riddenFrame(square, alone).frame;
    expect(ridden.across).toEqual([...square.across, alone.line]);
    expect(ridden.down).toBe(square.down);
    expect(riddenFrame(three, rows).frame.down).toEqual([...three.down, rows.line]);
    expect(riddenFrame(three, rows).frame.across).toBe(three.across);
    expect(riddenFrame(three, rows).rides).toEqual([]);
  });

  it("stands the riders' edges and the moving dividers on the gesture's line, their px as they were", () => {
    const ridden = riddenFrame(square, alone).frame;
    expect(ridden.tiles[0]).toEqual({ ...square.tiles[0], right: { line: 3, px: 0 } });
    expect(ridden.tiles[1]).toEqual({ ...square.tiles[1], left: { line: 3, px: 6 } });
    expect(ridden.dividers[1]).toEqual({ ...square.dividers[1], line: 3 });
  });

  it("leaves every edge and divider the track does not name where it stood, on the press's own line too", () => {
    const ridden = riddenFrame(square, alone).frame;
    // c|d stands on the very line a|b does at the press, and stays on it.
    expect(ridden.tiles[2]).toEqual(square.tiles[2]);
    expect(ridden.tiles[3]).toEqual(square.tiles[3]);
    expect(ridden.dividers[0]).toEqual(square.dividers[0]);
    expect(ridden.dividers[2]).toEqual(square.dividers[2]);
    // Linked, both rows ride.
    const both = riddenFrame(square, linked).frame;
    expect(both.tiles.map((tile) => [tile.left.line, tile.right.line])).toEqual([
      [0, 3],
      [3, 1],
      [0, 3],
      [3, 1],
    ]);
    expect(both.dividers.map((divider) => divider.line)).toEqual([2, 3, 3]);
  });

  it("names the dividers it moves, as it lays them on the gesture's line, and none it leaves", () => {
    const { frame: ridden, lines } = riddenFrame(square, alone);
    expect(lines).toEqual([{ key: "across:a:b", axis: "across", style: dividerStyle(ridden.dividers[1]) }]);
    expect(lines[0].style.left).toBe("calc(var(--kd-x3) + 0px)");
    const both = riddenFrame(square, linked);
    expect(both.lines.map((line) => line.key)).toEqual(["across:a:b", "across:c:d"]);
    expect(riddenFrame(three, rows).lines.map((line) => line.key)).toEqual(["down:pane-2:pane-3"]);
  });

  it("lands every tile where the press's frame does, the gesture's line where the press stood", () => {
    expect(riddenAt(riddenFrame(square, linked), linked, 0, 742, 470)).toEqual(square.tiles.map((tile) => boxAt(square, tile, 742, 470)));
    expect(riddenAt(riddenFrame(three, rows), rows, 0, 742, 470)).toEqual(three.tiles.map((tile) => boxAt(three, tile, 742, 470)));
  });
});

describe("riddenFrame — a split inside a part that moves", () => {
  it("lays each inner edge's line, then each inner divider's, as one of its own, where it stood, before the gesture's line — the edge or the divider on it, its px as it was", () => {
    const { frame: ridden } = riddenFrame(stack, stacked);
    expect(ridden.down).toEqual([...stack.down, stack.down[3], stack.down[3], stack.down[3], stacked.line]);
    expect(ridden.across).toBe(stack.across);
    expect(ridden.tiles).toEqual([
      { ...stack.tiles[0], bottom: { line: 4, px: 0 } },
      { ...stack.tiles[1], top: { line: 5, px: 6 }, bottom: { line: 7, px: 0 } },
      { ...stack.tiles[2], top: { line: 7, px: 6 } },
    ]);
    expect(ridden.dividers).toEqual([
      { ...stack.dividers[0], line: 7 },
      { ...stack.dividers[1], line: 6 },
    ]);
    expect(gestureLine(ridden, stacked, 0).name).toBe("--kd-y7");
  });

  it("rides each inner line on the gesture's line by its share of how far that one went", () => {
    const went = "var(--kd-y7) - calc(0.5 * 100% + -6px)";
    expect(riddenFrame(stack, stacked).rides).toEqual([
      { name: "--kd-y4", value: `calc(0.25 * 100% + -6px + 0.5 * (${went}))` },
      { name: "--kd-y5", value: `calc(0.25 * 100% + -6px + 0.5 * (${went}))` },
      { name: "--kd-y6", value: `calc(0.25 * 100% + -6px + 0.5 * (${went}))` },
    ]);
  });

  it("holds the rides over the lines the frame lays, on the grid's box", () => {
    const { frame: ridden, rides } = riddenFrame(stack, stacked);
    const style = boundaryStyle(ridden, rides);
    expect(style["--kd-y4"]).toBe(rides[0].value);
    expect(style["--kd-y5"]).toBe(rides[1].value);
    expect(style["--kd-y6"]).toBe(rides[2].value);
    expect(style["--kd-y7"]).toBe("calc(0.5 * 100% + -6px)");
    expect(boundaryStyle(ridden)["--kd-y4"]).toBe("calc(0.25 * 100% + -6px)");
  });

  it("stands the handle between a and b where a ends as the line goes, not on the press's line", () => {
    const ridden = riddenFrame(stack, stacked);
    const handleTop = (by: number) => {
      const line = gestureLine(ridden.frame, stacked, by);
      const lines: Lines = { ...boundaryStyle(ridden.frame, ridden.rides), [line.name]: line.value };
      return sideAt(dividerStyle(ridden.frame.dividers[1]).top, lines, 470);
    };
    // At the press, where a ends; 40 px down, a 131.5 tall; 100 px up,
    // 61.5 — as a's tile goes (below).
    expect(handleTop(0)).toBe(111.5);
    expect(handleTop(40)).toBe(131.5);
    expect(handleTop(-100)).toBe(61.5);
  });

  it("stands every tile where the press does at the press, and where a release lays it as the line goes: a and b each half the part", () => {
    expect(riddenAt(riddenFrame(stack, stacked), stacked, 0, 742, 470)).toEqual(stack.tiles.map((tile) => boxAt(stack, tile, 742, 470)));
    // 40 px down, the first part 269 tall: a and b each (269 − 6) / 2.
    expect(riddenAt(riddenFrame(stack, stacked), stacked, 40, 742, 470)).toEqual([
      [6, 0, 730, 131.5],
      [6, 137.5, 730, 131.5],
      [6, 275, 730, 189],
    ]);
    // 100 px up, the first part 129 tall: neither crosses nor goes.
    expect(riddenAt(riddenFrame(stack, stacked), stacked, -100, 742, 470)).toEqual([
      [6, 0, 730, 61.5],
      [6, 67.5, 730, 61.5],
      [6, 135, 730, 329],
    ]);
  });
});

describe("gestureLine", () => {
  it("is the ridden frame's gesture line, as boundaryStyle writes it, at the press", () => {
    const ridden = riddenFrame(square, alone).frame;
    const line = gestureLine(ridden, alone, 0);
    expect(line).toEqual({ name: "--kd-x3", value: "calc(0.5 * 100% + -3px)" });
    expect(boundaryStyle(ridden)[line.name]).toBe(line.value);
    expect(gestureLine(riddenFrame(three, rows).frame, rows, 0).name).toBe("--kd-y3");
  });

  it("moves exactly what rides the line by the px it went: the one property moves the first row alone", () => {
    expect(riddenAt(riddenFrame(square, alone), alone, 40, 742, 470)).toEqual([
      [6, 0, 402, 229],
      [414, 0, 322, 229],
      [6, 235, 362, 229],
      [374, 235, 362, 229],
    ]);
    expect(riddenAt(riddenFrame(square, linked), linked, -50, 742, 470)).toEqual([
      [6, 0, 312, 229],
      [324, 0, 412, 229],
      [6, 235, 312, 229],
      [324, 235, 412, 229],
    ]);
  });

  it("moves a boundary down the same way: the first row taller, pane-3 shorter", () => {
    expect(riddenAt(riddenFrame(three, rows), rows, 30, 742, 470)).toEqual([
      [6, 0, 362, 259],
      [374, 0, 362, 259],
      [6, 265, 730, 199],
    ]);
  });
});

/** The tiles of the frame a corner's gesture rides, [x, y, width, height],
 * in a box of `width`×`height`, with the vertical boundary's line `x` px
 * from the press and the horizontal one's `y` — the lines riding either by
 * a share of its way, as they ride — and its corners' handles, [x, y]. */
const cornerRiddenAt = ({ frame: ridden, rides }: RiddenFrame, corner: CornerTrack, x: number, y: number, width: number, height: number) => {
  const across = gestureLine(ridden, corner.across, x);
  const down = gestureLine(ridden, corner.down, y);
  const lines: Lines = { ...boundaryStyle(ridden, rides), [across.name]: across.value, [down.name]: down.value };
  return {
    tiles: ridden.tiles.map((tile) => {
      const style = tileStyle(tile);
      return [sideAt(style.left, lines, width), sideAt(style.top, lines, height), sideAt(style.width, lines, width), sideAt(style.height, lines, height)];
    }),
    handles: cornerPlaces(ridden).map(({ style }) => [sideAt(style.left, lines, width), sideAt(style.top, lines, height)]),
  };
};

/** The rows of `square` pressed apart: the first row's bottoms and the
 * second's tops ride. */
const squareRows = trackOf(
  "down",
  square.down[2],
  [
    { pane: "a", edge: "bottom" },
    { pane: "b", edge: "bottom" },
    { pane: "c", edge: "top" },
    { pane: "d", edge: "top" },
  ],
  [{ before: "b", after: "c" }],
);

/** `square`'s cross pressed: the rows' boundaries across, linked — the two
 * that meet there — and the boundary between the rows. */
const cross: CornerTrack = { rev: 1, across: linked, down: squareRows, past: [] };

/**
 * `stack` beside d, as the arrangement lays a split across of the stack and
 * d under the same gap and padding: the boundary across between them on x2,
 * at half the width less 3, the stack's boundaries on y2 and y3 ending on
 * it — two T's. In a box of 742×470 the tiles are [6,0,362,111.5],
 * [6,117.5,362,111.5], [6,235,362,229] and [374,0,362,464].
 */
const beside: Frame = {
  across: three.across,
  down: stack.down,
  tiles: [
    { pane: "a", left: { line: 0, px: 6 }, right: { line: 2, px: 0 }, top: { line: 0, px: 0 }, bottom: { line: 3, px: 0 }, hole: HOLE },
    { pane: "b", left: { line: 0, px: 6 }, right: { line: 2, px: 0 }, top: { line: 3, px: 6 }, bottom: { line: 2, px: 0 }, hole: HOLE },
    { pane: "c", left: { line: 0, px: 6 }, right: { line: 2, px: 0 }, top: { line: 2, px: 6 }, bottom: { line: 1, px: -6 }, hole: HOLE },
    { pane: "d", left: { line: 2, px: 6 }, right: { line: 1, px: -6 }, top: { line: 0, px: 0 }, bottom: { line: 1, px: -6 }, hole: HOLE },
  ],
  dividers: [
    { between: { before: "c", after: "d" }, axis: "across", line: 2, from: { line: 0, px: 0 }, to: { line: 1, px: -6 } },
    { between: { before: "b", after: "c" }, axis: "down", line: 2, from: { line: 0, px: 6 }, to: { line: 2, px: 0 } },
    { between: { before: "a", after: "b" }, axis: "down", line: 3, from: { line: 0, px: 6 }, to: { line: 2, px: 0 } },
  ],
  corners: [
    { across: [{ before: "c", after: "d" }], down: [{ before: "b", after: "c" }] },
    { across: [{ before: "c", after: "d" }], down: [{ before: "a", after: "b" }] },
  ],
  tray: false,
};

/** The T between the stack's parts pressed: the stack's right edges and d's
 * left ride the boundary across; b's bottom and c's top ride the one down,
 * and the line between a and b — its divider too — goes half its way. */
const besideT: CornerTrack = {
  rev: 1,
  across: trackOf(
    "across",
    beside.across[2],
    [
      { pane: "a", edge: "right" },
      { pane: "b", edge: "right" },
      { pane: "c", edge: "right" },
      { pane: "d", edge: "left" },
    ],
    [{ before: "c", after: "d" }],
  ),
  down: stacked,
  past: [],
};

describe("cornerOwn", () => {
  it("knows a corner by the first divider of each axis that meets there", () => {
    expect(cornerOwn(square.corners[0])).toEqual({ across: { before: "a", after: "b" }, down: { before: "b", after: "c" } });
    expect(cornerOwn({ across: [{ before: "b", after: "c" }], down: [{ before: "a", after: "b" }, { before: "c", after: "d" }] })).toEqual({
      across: { before: "b", after: "c" },
      down: { before: "a", after: "b" },
    });
  });
});

describe("cornerMembers", () => {
  it("holds the members of every divider that meets at a corner, across then down, each once", () => {
    // A cross: d stands beside c in the second row, past the first divider
    // across.
    expect(cornerMembers(square.corners[0])).toEqual(["a", "b", "c", "d"]);
    expect(cornerMembers(three.corners[0])).toEqual(["pane-1", "pane-2", "pane-3"]);
  });
});

describe("cornerPlaces", () => {
  it("reads a corner's handle off the line of its own divider across and its own one down, and knows it by them", () => {
    expect(cornerPlaces(three)).toEqual([{ corner: three.corners[0], key: "pane-1:pane-2|pane-2:pane-3", style: { left: "calc(var(--kd-x2) + 0px)", top: "calc(var(--kd-y2) + 0px)" } }]);
    expect(cornerPlaces(beside).map(({ key, style }) => [key, style])).toEqual([
      ["c:d|b:c", { left: "calc(var(--kd-x2) + 0px)", top: "calc(var(--kd-y2) + 0px)" }],
      ["c:d|a:b", { left: "calc(var(--kd-x2) + 0px)", top: "calc(var(--kd-y3) + 0px)" }],
    ]);
    // A cross: the handle on its own divider across's line, of the two.
    expect(cornerPlaces(square).map(({ key }) => key)).toEqual(["a:b|b:c"]);
  });

  it("stands each handle where the gaps of its two boundaries start, whatever the box", () => {
    const at = (frame: Frame, width: number, height: number) => {
      const lines = boundaryStyle(frame);
      return cornerPlaces(frame).map(({ style }) => [sideAt(style.left, lines, width), sideAt(style.top, lines, height)]);
    };
    // pane-1 ends at 368, the first row at 229.
    expect(at(three, 742, 470)).toEqual([[368, 229]]);
    expect(at(square, 742, 470)).toEqual([[368, 229]]);
    expect(at(three, 1382, 870)).toEqual([[688, 429]]);
  });

  it("gives no handle to a frame with no corner, nor to a corner whose divider of either axis the frame does not have", () => {
    expect(cornerPlaces(tiled(["pane-1", "pane-2"]))).toEqual([]);
    const rows = three.corners[0].down;
    expect(cornerPlaces({ ...three, corners: [{ across: [{ before: "pane-9", after: "pane-1" }], down: rows }] })).toEqual([]);
    // The rows' divider is down, not across: no line across to stand on.
    expect(cornerPlaces({ ...three, corners: [{ across: rows, down: rows }] })).toEqual([]);
    expect(cornerPlaces({ ...three, corners: [{ across: [], down: rows }] })).toEqual([]);
  });

  it("goes with both boundaries in the frame a corner's gesture rides", () => {
    expect(cornerRiddenAt(cornerRidden(square, cross), cross, 40, 30, 742, 470).handles).toEqual([[408, 259]]);
    expect(cornerRiddenAt(cornerRidden(square, cross), cross, -50, -20, 742, 470).handles).toEqual([[318, 209]]);
  });
});

describe("cornerNearest", () => {
  /** Two T's nearer than a handle's size, in a box of 742×470: A where a|b
   * crosses a|c at (300, 200) — its lines a share of the box — and B where
   * c|d crosses b|d at (309, 219). Each handle's centre stands on its
   * crossing alike; their 20 px squares share a band. */
  const divider = (before: string, after: string, axis: "across" | "down", line: number): Divider => ({
    between: { before, after },
    axis,
    line,
    from: { line: 0, px: 0 },
    to: { line: 1, px: 0 },
  });
  const near: Frame = {
    across: [{ of: 0, px: 0 }, { of: 1, px: 0 }, { of: 0.5, px: -71 }, { of: 0, px: 309 }],
    down: [{ of: 0, px: 0 }, { of: 1, px: 0 }, { of: 0.5, px: -35 }, { of: 0, px: 219 }],
    tiles: [],
    dividers: [divider("a", "b", "across", 2), divider("c", "d", "across", 3), divider("a", "c", "down", 2), divider("b", "d", "down", 3)],
    corners: [
      { across: [{ before: "a", after: "b" }], down: [{ before: "a", after: "c" }] },
      { across: [{ before: "c", after: "d" }], down: [{ before: "b", after: "d" }] },
    ],
    tray: false,
  };
  const [a, b] = near.corners;
  const box = { width: 742, height: 470 };

  it("leaves a press in one square with the corner whose handle caught it", () => {
    // 9 px off A's centre both ways: B's centre lies 9 right and 19 down
    // of A's, 10 off — past B's square.
    expect(cornerNearest(near, box, a, { x: 9, y: 9 })).toBe(a);
    expect(cornerNearest(near, box, b, { x: -9, y: -9 })).toBe(b);
    expect(cornerNearest(near, box, a, { x: -10, y: 0 })).toBe(a);
  });

  it("gives a press where two squares meet to the corner whose centre is nearer, whichever handle lies on top", () => {
    // B's handle, drawn after A's, catches a press on A's centre.
    expect(cornerNearest(near, box, b, { x: -9, y: -19 })).toBe(a);
    expect(cornerNearest(near, box, a, { x: 9, y: 19 })).toBe(b);
    expect(cornerNearest(near, box, b, { x: -6, y: -12 })).toBe(a);
    expect(cornerNearest(near, box, a, { x: 6, y: 12 })).toBe(b);
  });

  it("measures by the larger of the two distances, as a handle's square reaches, the one pressed on a tie", () => {
    // 9 px off A's centre both ways, 10 px off B's down: in A's square and
    // not B's, though nearer B's centre in a straight line.
    expect(cornerNearest(near, box, b, { x: 0, y: -10 })).toBe(a);
    // 9.6 down of A's centre and 5 left, 9.4 up of B's and 14 left: A's,
    // though nearer B's down alone.
    expect(cornerNearest(near, box, a, { x: -5, y: 9.6 })).toBe(a);
    // 10 up of B's centre, 9 down and 7 right of A's.
    expect(cornerNearest(near, box, b, { x: -2, y: -10 })).toBe(a);
    // Halfway: 9.5 px off either.
    expect(cornerNearest(near, box, b, { x: -4.5, y: -9.5 })).toBe(b);
    expect(cornerNearest(near, box, a, { x: 4.5, y: 9.5 })).toBe(a);
  });

  it("reads each crossing off the frame's lines at the box's size", () => {
    // In a box of 1000×600, A's crossing stands at (429, 265): 120 right
    // and 46 down of B's.
    expect(cornerNearest(near, { width: 1000, height: 600 }, b, { x: 120, y: 46 })).toBe(a);
    expect(cornerNearest(near, box, b, { x: 120, y: 46 })).toBe(b);
  });

  it("leaves a press with the corner pressed when the frame lays it no handle", () => {
    expect(cornerNearest({ ...near, dividers: [] }, box, b, { x: -9, y: -19 })).toBe(b);
  });
});

describe("cornerRidden", () => {
  it("lays each boundary's line as one more on its own axis, and stands what each moves on it", () => {
    const { frame: ridden, rides } = cornerRidden(square, cross);
    expect(ridden.across).toEqual([...square.across, linked.line]);
    expect(ridden.down).toEqual([...square.down, squareRows.line]);
    expect(rides).toEqual([]);
    expect(ridden.tiles).toEqual([
      { ...square.tiles[0], right: { line: 3, px: 0 }, bottom: { line: 3, px: 0 } },
      { ...square.tiles[1], left: { line: 3, px: 6 }, bottom: { line: 3, px: 0 } },
      { ...square.tiles[2], right: { line: 3, px: 0 }, top: { line: 3, px: 6 } },
      { ...square.tiles[3], left: { line: 3, px: 6 }, top: { line: 3, px: 6 } },
    ]);
    expect(ridden.dividers.map((divider) => divider.line)).toEqual([3, 3, 3]);
    expect([gestureLine(ridden, cross.across, 0).name, gestureLine(ridden, cross.down, 0).name]).toEqual(["--kd-x3", "--kd-y3"]);
  });

  it("names the dividers either boundary moves, as the frame both ride lays them", () => {
    const { frame: ridden, lines } = cornerRidden(square, cross);
    expect(lines).toEqual(
      [ridden.dividers[0], ridden.dividers[1], ridden.dividers[2]].map((divider) => ({
        key: `${divider.axis}:${divider.between.before}:${divider.between.after}`,
        axis: divider.axis,
        style: dividerStyle(divider),
      })),
    );
    expect(lines.map((line) => line.axis)).toEqual(["down", "across", "across"]);
  });

  it("lands every tile where the press's frame does at the press, and a tile both boundaries move at the press's place plus each one's travel", () => {
    const ridden = cornerRidden(square, cross);
    expect(cornerRiddenAt(ridden, cross, 0, 0, 742, 470).tiles).toEqual(square.tiles.map((tile) => boxAt(square, tile, 742, 470)));
    expect(cornerRiddenAt(ridden, cross, 40, 30, 742, 470).tiles).toEqual([
      [6, 0, 402, 259],
      [414, 0, 322, 259],
      [6, 265, 402, 199],
      [414, 265, 322, 199],
    ]);
  });

  it("moves with each boundary's line only what is on that one's axis", () => {
    const ridden = cornerRidden(square, cross);
    expect(cornerRiddenAt(ridden, cross, 40, 0, 742, 470).tiles).toEqual([
      [6, 0, 402, 229],
      [414, 0, 322, 229],
      [6, 235, 402, 229],
      [414, 235, 322, 229],
    ]);
    expect(cornerRiddenAt(ridden, cross, 0, 30, 742, 470).tiles).toEqual([
      [6, 0, 362, 259],
      [374, 0, 362, 259],
      [6, 265, 362, 199],
      [374, 265, 362, 199],
    ]);
  });

  it("rides the lines inside a part either boundary moves by their shares, and each handle with the lines it stands on", () => {
    const ridden = cornerRidden(beside, besideT);
    expect(ridden.rides.map((ride) => ride.name)).toEqual(["--kd-y4", "--kd-y5", "--kd-y6"]);
    const at = cornerRiddenAt(ridden, besideT, 40, 30, 742, 470);
    // 30 px down, the stack's first part 259 tall: a and b each (259 − 6) / 2.
    expect(at.tiles).toEqual([
      [6, 0, 402, 126.5],
      [6, 132.5, 402, 126.5],
      [6, 265, 402, 199],
      [414, 0, 322, 464],
    ]);
    expect(at.handles).toEqual([
      [408, 259],
      [408, 126.5],
    ]);
  });
});
