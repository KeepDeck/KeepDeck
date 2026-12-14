/**
 * The stage's frame as CSS, and the place each member of the open team takes
 * on it.
 *
 * A frame's line is `of` the grid's box plus `px`, from the box's start. The
 * box's own element holds each line as one custom property, and a tile's
 * edges are `calc()` chains over the lines they stand on. A line's
 * percentage is resolved where it is read: a tile's `left` and `width`
 * against the box's width, its `top` and `height` against its height. So a
 * resize, full screen, the tray and the dock change the box, and the tiles
 * follow it in CSS: nothing here knows the box's size, and no render is
 * asked for one.
 */
import type { Edge } from "../../ipc/generated/arrangement/Edge";
import type { Frame } from "../../ipc/generated/arrangement/Frame";
import type { Line } from "../../ipc/generated/arrangement/Line";
import type { Tile } from "../../ipc/generated/arrangement/Tile";
import type { HoleForm } from "../../ipc/generated/terminal/HoleForm";
import { aloneOnGrid, type StageFrame } from "./frameKey";

/** The axis a line lies on: `x` across the box's width, `y` down its
 * height. */
type Axis = "x" | "y";

/** The custom property that holds line `at` of `axis`. */
const lineVar = (axis: Axis, at: number) => `--kd-${axis}${at}` as const;

/** The grid's box's custom properties: one per line, `--kd-x<i>` for the
 * lines across, `--kd-y<i>` for those down. */
export type BoundaryStyle = Partial<Record<ReturnType<typeof lineVar>, string>>;

/** A tile's box, each side a `calc()` chain over the lines of its edges. A
 * type, not an interface: React's style takes it as it stands. */
export type TileStyle = {
  left: string;
  top: string;
  width: string;
  height: string;
};

/** A line as CSS: its share of the box and its px, as the frame gives them. */
const lineCss = (line: Line) => `calc(${String(line.of)} * 100% + ${String(line.px)}px)`;

/** One custom property for each line of `frame`, on the grid's box. */
export function boundaryStyle(frame: Frame): BoundaryStyle {
  const style: BoundaryStyle = {};
  frame.across.forEach((line, at) => {
    style[lineVar("x", at)] = lineCss(line);
  });
  frame.down.forEach((line, at) => {
    style[lineVar("y", at)] = lineCss(line);
  });
  return style;
}

/** An edge, as a `calc()` sum: its line, then its px past it. */
const edgeSum = (axis: Axis, edge: Edge) => `var(${lineVar(axis, edge.line)}) + ${String(edge.px)}px`;

/** The span from edge `start` to edge `end`: the end's sum less the start's. */
const spanCss = (axis: Axis, start: Edge, end: Edge) =>
  `calc(${edgeSum(axis, end)} - var(${lineVar(axis, start.line)}) - ${String(start.px)}px)`;

/** Where `tile` lies in the grid's box: each side read off the lines of its
 * edges. */
export function tileStyle(tile: Tile): TileStyle {
  return {
    left: `calc(${edgeSum("x", tile.left)})`,
    top: `calc(${edgeSum("y", tile.top)})`,
    width: spanCss("x", tile.left, tile.right),
    height: spanCss("y", tile.top, tile.bottom),
  };
}

/** Where a pane stands on the stage. */
export interface Place {
  /** Its tile's box; null when the frame gives it no tile. */
  style: TileStyle | null;
  /** Its tile's hole as a form of the stage's area, as the frame gives it;
   * null when the frame gives it no tile. */
  form: HoleForm | null;
  /** On screen: it has a tile, on the workspace shown. */
  visible: boolean;
  /** Mounted but not drawn (display:none): it has no tile — minimized,
   * asleep in the tray, behind a maximized member, or off the open team. */
  hidden: boolean;
  /** Maximized: shown alone. */
  focused: boolean;
  /** The only member on the grid. */
  solo: boolean;
  /** Fills the stage: maximized, or the only member on the grid. */
  fullBleed: boolean;
}

/** The place of a pane the frame gives no tile — and of every pane of a
 * workspace with no frame. */
export const OFF_GRID: Place = {
  style: null,
  form: null,
  visible: false,
  hidden: true,
  focused: false,
  solo: false,
  fullBleed: false,
};

/**
 * The place of each member of the team `shown` frames, on a workspace that
 * is the one on screen when `active`: a member with a tile stands on it,
 * its terminal counted by the tile's hole's form, and one without is
 * hidden. A pane not in the map — another team's — is OFF_GRID, and so is
 * every pane of a workspace with no frame (`shown` null).
 */
export function placesOf(shown: StageFrame | null, active: boolean): ReadonlyMap<string, Place> {
  const places = new Map<string, Place>();
  if (shown === null) return places;
  const { ask, frame } = shown;
  const tiles = new Map(frame.tiles.map((tile) => [tile.pane, tile]));
  const solo = aloneOnGrid(ask);
  for (const member of ask.members) {
    const tile = tiles.get(member);
    if (tile === undefined) {
      places.set(member, OFF_GRID);
      continue;
    }
    const focused = member === ask.view.maximized;
    places.set(member, { style: tileStyle(tile), form: tile.hole, visible: active, hidden: false, focused, solo, fullBleed: focused || solo });
  }
  return places;
}
