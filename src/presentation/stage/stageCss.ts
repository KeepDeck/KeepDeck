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
 * asked for one. A divider's handle is read off the lines the same way, and
 * a divider's gesture lays one line more that what it moves rides — and a
 * line of its own for each edge and each divider inside a part that moves,
 * riding that one by its share: a drag writes that one property, and no
 * render is asked for it either. A corner's handle is read off the lines of
 * the dividers that meet there, and a corner's gesture lays such a line on
 * each axis: a drag writes one property for each.
 */
import type { Axis as SplitAxis } from "../../ipc/generated/arrangement/Axis";
import type { Between } from "../../ipc/generated/arrangement/Between";
import type { Corner } from "../../ipc/generated/arrangement/Corner";
import type { CornerTrack } from "../../ipc/generated/arrangement/CornerTrack";
import type { Divider } from "../../ipc/generated/arrangement/Divider";
import type { Edge } from "../../ipc/generated/arrangement/Edge";
import type { Frame } from "../../ipc/generated/arrangement/Frame";
import type { Line } from "../../ipc/generated/arrangement/Line";
import type { Tile } from "../../ipc/generated/arrangement/Tile";
import type { TileEdge } from "../../ipc/generated/arrangement/TileEdge";
import type { Track } from "../../ipc/generated/arrangement/Track";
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

/** One custom property for each line of `frame`, on the grid's box — the
 * lines `rides` names as they ride a divider's gesture (`riddenFrame`). */
export function boundaryStyle(frame: Frame, rides: readonly LineProperty[] = []): BoundaryStyle {
  const style: BoundaryStyle = {};
  frame.across.forEach((line, at) => {
    style[lineVar("x", at)] = lineCss(line);
  });
  frame.down.forEach((line, at) => {
    style[lineVar("y", at)] = lineCss(line);
  });
  for (const ride of rides) style[ride.name] = ride.value;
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

/** The axis of a split's lines: a split across lays its boundaries on the
 * lines across the box's width, one down on those down its height. */
const LINES_OF: Record<SplitAxis, Axis> = { across: "x", down: "y" };

/** The axis of the lines a split along `axis` lays its boundaries on — the
 * axis they move along: `x` for a split across, `y` for one down. */
export const lineAxis = (axis: SplitAxis): Axis => LINES_OF[axis];

/** A divider's handle's box: where its line stands, and its length along
 * the line, from the edge it starts at — `left`, `top` and `height` for a
 * line across, `left`, `top` and `width` for one down. Its depth across
 * the line, the zone a press is caught in, is the stylesheet's. */
export type DividerStyle = { left: string; top: string; width?: string; height?: string };

/** Where line `at` of `axis` stands, as a side of a handle's box. */
const lineSide = (axis: Axis, at: number) => `calc(${edgeSum(axis, { line: at, px: 0 })})`;

/** Where `divider`'s handle lies in the grid's box: on its line, from the
 * edge `from` to the edge `to` on the other axis's lines — read off the
 * lines as a tile's sides are. */
export function dividerStyle(divider: Divider): DividerStyle {
  const on = lineSide(LINES_OF[divider.axis], divider.line);
  if (divider.axis === "across") {
    return { left: on, top: `calc(${edgeSum("y", divider.from)})`, height: spanCss("y", divider.from, divider.to) };
  }
  return { left: `calc(${edgeSum("x", divider.from)})`, top: on, width: spanCss("x", divider.from, divider.to) };
}

/** The lines of `frame` a split along `axis` lays its boundaries on. */
const linesAlong = (frame: Frame, axis: SplitAxis) => (axis === "across" ? frame.across : frame.down);

/** The same two members a divider stands between. */
const sameBetween = (a: Between, b: Between) => a.before === b.before && a.after === b.after;

/** A corner's handle's box: where the lines of its two boundaries cross —
 * `left` on the vertical one's, `top` on the horizontal one's. Its size,
 * the zone a press is caught in, is the stylesheet's. */
export type CornerStyle = { left: string; top: string };

/** The dividers a corner is known by: of each axis that meets there, the
 * first — its own, as the frame lays it. Its handle stands on their lines,
 * and its gesture is asked by them. */
export function cornerOwn(corner: Corner): { across: Between; down: Between } {
  return { across: corner.across[0], down: corner.down[0] };
}

/** The members a corner's gesture holds: those every divider that meets
 * there stands between — across, then down — each once. A member of any
 * of them gone off the tiles leaves the press's picture behind. */
export function cornerMembers({ across, down }: Corner): string[] {
  return [...new Set([...across, ...down].flatMap(({ before, after }) => [before, after]))];
}

/** A corner of the frame, the key its handle is known by among the
 * frame's, and where the handle lies. */
export interface CornerPlace {
  corner: Corner;
  key: string;
  style: CornerStyle;
}

/** Each corner of `frame` that has a handle, in the frame's order, with
 * the lines its handle stands on: those of its own dividers (`cornerOwn`),
 * the one across (`x`) and the one down (`y`), read off the dividers of
 * `frame` itself. A corner whose divider the frame does not have has no
 * handle. */
function cornerLines(frame: Frame): { corner: Corner; own: { across: Between; down: Between }; x: number; y: number }[] {
  const lineOf = (axis: SplitAxis, between: Between | undefined) =>
    frame.dividers.find((divider) => divider.axis === axis && between !== undefined && sameBetween(divider.between, between))?.line;
  return frame.corners.flatMap((corner) => {
    const own = cornerOwn(corner);
    const x = lineOf("across", own.across);
    const y = lineOf("down", own.down);
    return x === undefined || y === undefined ? [] : [{ corner, own, x, y }];
  });
}

/** Where the handle of each corner of `frame` lies in the grid's box, in
 * the frame's order: on the lines of its own dividers (`cornerLines`) —
 * of `frame` itself, so in the frame a gesture rides (`riddenFrame`,
 * `cornerRidden`) a handle goes with the boundaries it is on — known by
 * those two. */
export function cornerPlaces(frame: Frame): CornerPlace[] {
  return cornerLines(frame).map(({ corner, own, x, y }) => ({
    corner,
    key: `${own.across.before}:${own.across.after}|${own.down.before}:${own.down.after}`,
    style: { left: lineSide("x", x), top: lineSide("y", y) },
  }));
}

/** The grid's box's size, in px. */
export interface BoxSize {
  width: number;
  height: number;
}

/** A point's offset in px, across and down. */
export interface BoxPoint {
  x: number;
  y: number;
}

/** Where `line` stands in a box `size` px long, as `lineCss` lays it. */
const lineAt = (line: Line, size: number) => line.of * size + line.px;

/**
 * The corner a press caught by `pressed`'s handle belongs to, the press
 * `off` px from that handle's centre in the grid's box of `size` px: of the
 * corners of `frame` with a handle, the one whose handle's centre is
 * nearest — by the larger of the two distances, as a handle's square
 * reaches — `pressed` unless another is nearer. Every handle stands on its
 * crossing alike, so another's centre lies from `pressed`'s as its crossing
 * does from `pressed`'s. Two corners nearer than a handle's size share part
 * of their squares, and whichever handle lies on top catches a press there:
 * a press belongs to the corner it is nearer, and one in a single square
 * stays that square's.
 */
export function cornerNearest(frame: Frame, size: BoxSize, pressed: Corner, off: BoxPoint): Corner {
  const lines = cornerLines(frame);
  const own = lines.find(({ corner }) => corner === pressed);
  if (own === undefined) return pressed;
  const crossing = ({ x, y }: { x: number; y: number }) => ({ x: lineAt(frame.across[x], size.width), y: lineAt(frame.down[y], size.height) });
  const from = crossing(own);
  let nearest = { corner: pressed, by: Math.max(Math.abs(off.x), Math.abs(off.y)) };
  for (const other of lines) {
    const at = crossing(other);
    const by = Math.max(Math.abs(at.x - from.x - off.x), Math.abs(at.y - from.y - off.y));
    if (by < nearest.by) nearest = { corner: other.corner, by };
  }
  return nearest.corner;
}

/** One custom property of the grid's box: its `name` and its `value`. */
export interface LineProperty {
  name: ReturnType<typeof lineVar>;
  value: string;
}

/** The press's frame as a divider's gesture rides it (`riddenFrame`). */
export interface RiddenFrame {
  /** The frame, its lines the gesture moves laid as lines of their own. */
  frame: Frame;
  /** The grid's box's properties of the lines that ride the gesture's line
   * by a share of its way, over those `boundaryStyle` writes of the frame. */
  rides: LineProperty[];
  /** The dividers the gesture moves, as the frame lays them on its lines
   * (`gestureLines`). */
  lines: GestureLine[];
}

/** A divider the gesture moves: on its axis, where it stands in the grid's
 * box — a handle's box (`dividerStyle`), riding the gesture's line — known
 * by the members it stands between. */
export interface GestureLine {
  key: string;
  axis: SplitAxis;
  style: DividerStyle;
}

/** The dividers of `frame` — laid as a gesture rides it — that move with
 * one of its `tracks`, in the frame's order: those a track names moving. */
function gestureLines(frame: Frame, tracks: readonly Track[]): GestureLine[] {
  return frame.dividers
    .filter((divider) => tracks.some((track) => track.moving.some((between) => sameBetween(between, divider.between))))
    .map((divider) => ({ key: `${divider.axis}:${divider.between.before}:${divider.between.after}`, axis: divider.axis, style: dividerStyle(divider) }));
}

/** `tile` with its `edge` on line `line` of its axis, its px past it as it
 * was. */
const onLine = (tile: Tile, edge: TileEdge, line: number): Tile => ({ ...tile, [edge]: { line, px: tile[edge].px } });

/**
 * The press's `frame` as a divider's gesture rides it: the track's `line`
 * laid as one line more on the track's axis — the gesture's line, the last
 * of them — and each tile edge the track's `riders` names, and the line of
 * each divider it moves, on it, their px past it as they were. Each edge
 * the track's `inner` names, then each divider its `innerDividers` names,
 * stands on a line of its own, laid before the gesture's where its own line
 * stood, and riding the gesture's line by its share of its way (`rides`).
 * Every other edge and divider stands where it stood, on the press's own
 * line too: writing the gesture's line moves exactly what the track says
 * moves, as far as it says. The dividers on the gesture's line are its
 * `lines`.
 */
export function riddenFrame(frame: Frame, track: Track): RiddenFrame {
  const axis = LINES_OF[track.axis];
  const lines = linesAlong(frame, track.axis);
  const byPane = new Map(frame.tiles.map((tile) => [tile.pane, tile]));
  const inner = track.inner.flatMap((edge) => {
    const tile = byPane.get(edge.pane);
    return tile === undefined ? [] : [{ ...edge, from: lines[tile[edge.edge].line] }];
  });
  const innerDividers = track.innerDividers.flatMap((inside) => {
    const divider = frame.dividers.find(({ between }) => sameBetween(between, inside.between));
    return divider === undefined ? [] : [{ ...inside, from: lines[divider.line] }];
  });
  // The lines riding the gesture's: the inner edges', then the inner
  // dividers', each where its own line stood, with its share.
  const riding = [...inner, ...innerDividers];
  const gesture = lines.length + riding.length;
  const tiles = frame.tiles.map((tile) => {
    const within = inner.reduce<Tile>((at, edge, k) => (edge.pane === tile.pane ? onLine(at, edge.edge, lines.length + k) : at), tile);
    return track.riders.filter((rider) => rider.pane === tile.pane).reduce<Tile>((at, rider) => onLine(at, rider.edge, gesture), within);
  });
  const dividers = frame.dividers.map((divider) => {
    if (track.moving.some((between) => sameBetween(between, divider.between))) return { ...divider, line: gesture };
    const k = innerDividers.findIndex(({ between }) => sameBetween(between, divider.between));
    return k === -1 ? divider : { ...divider, line: lines.length + inner.length + k };
  });
  const laid = [...lines, ...riding.map((ride) => ride.from), track.line];
  // How far the gesture's line went: as written, less where it stood.
  const went = `var(${lineVar(axis, gesture)}) - ${lineCss(track.line)}`;
  const rides = riding.map((ride, k) => ({
    name: lineVar(axis, lines.length + k),
    value: `calc(${String(ride.from.of)} * 100% + ${String(ride.from.px)}px + ${String(ride.share)} * (${went}))`,
  }));
  const ridden = track.axis === "across" ? { ...frame, across: laid, tiles, dividers } : { ...frame, down: laid, tiles, dividers };
  return { frame: ridden, rides, lines: gestureLines(ridden, [track]) };
}

/** The press's `frame` as a corner's gesture rides it: ridden by the
 * vertical boundary's track (`riddenFrame`), then by the horizontal one's —
 * each laying its own line, the last of its axis, and moving only what is
 * on its axis, so neither moves what the other laid — and every line that
 * rides either one by a share of its way, those of the first, then those
 * of the second — and the dividers on either gesture's line its `lines`. */
export function cornerRidden(frame: Frame, corner: CornerTrack): RiddenFrame {
  const across = riddenFrame(frame, corner.across);
  const down = riddenFrame(across.frame, corner.down);
  return { frame: down.frame, rides: [...across.rides, ...down.rides], lines: gestureLines(down.frame, [corner.across, corner.down]) };
}

/** The gesture's line `by` px from the press, as the one property that
 * moves everything on it: the last line of `ridden`'s — the frame
 * `riddenFrame` made — along the track's axis, the track's line `by` px
 * past where it stood, as `boundaryStyle` writes a line. */
export function gestureLine(ridden: Frame, track: Track, by: number): LineProperty {
  return {
    name: lineVar(LINES_OF[track.axis], linesAlong(ridden, track.axis).length - 1),
    value: lineCss({ of: track.line.of, px: track.line.px + by }),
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
