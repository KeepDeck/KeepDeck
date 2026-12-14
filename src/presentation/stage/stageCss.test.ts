import { describe, expect, it } from "vitest";
import type { Frame } from "../../ipc/generated/arrangement/Frame";
import type { FrameAsk } from "../../ipc/generated/arrangement/FrameAsk";
import type { Tile } from "../../ipc/generated/arrangement/Tile";
import { boundaryStyle, OFF_GRID, placesOf, tileStyle } from "./stageCss";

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
  dividers: [],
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
  tray: false,
});

const ask = (members: string[], hidden: string[] = [], maximized: string | null = null): FrameAsk => ({
  team: "team-1",
  members,
  view: { hidden, maximized },
});

/** The grid's custom properties, by name. */
type Lines = Readonly<Record<string, string | undefined>>;

/** A line's custom property as CSS resolves it in a box `size` px long. */
function lineAt(lines: Lines, name: string, size: number): number {
  const value = lines[name];
  const match = value === undefined ? null : /^calc\((\S+) \* 100% \+ (\S+)px\)$/.exec(value);
  if (match === null) throw new Error(`no line ${name}: ${String(value)}`);
  return Number(match[1]) * size + Number(match[2]);
}

/** One side of a tile's style as CSS resolves it in a box `size` px long,
 * each line read off the grid's own properties. */
function sideAt(side: string, lines: Lines, size: number): number {
  const sum = /^calc\((.*)\)$/.exec(side);
  if (sum === null) throw new Error(`not a calc(): ${side}`);
  let total = 0;
  let sign = 1;
  for (const token of sum[1].split(" ")) {
    if (token === "+" || token === "-") {
      sign = token === "+" ? 1 : -1;
      continue;
    }
    const line = /^var\((--kd-[xy]\d+)\)$/.exec(token);
    const px = /^(-?[\d.e+-]+)px$/.exec(token);
    if (line !== null) total += sign * lineAt(lines, line[1], size);
    else if (px !== null) total += sign * Number(px[1]);
    else throw new Error(`a term CSS would not read here: ${token}`);
  }
  return total;
}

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
