/**
 * A divider's gesture as the stage follows it: the point of the divider's
 * track the cursor stands at, and what each tile of the press's picture
 * says there. The track is laid once, at the press, by the arrangement's
 * gesture (`arrangement_track`): the stop, the least size, how far past
 * it a release minimizes and where the boundary stands its split or its
 * pair in equal shares are in it as travel. Here the cursor's travel is
 * only looked up on it — no number of those rules is written on the page —
 * so where the boundary stands is a function of where the cursor is, and
 * going back retraces the way.
 *
 * A corner's gesture is two such tracks, laid by the same door: the
 * cursor's travel across the stage is looked up on the vertical boundary's,
 * its travel down on the horizontal one's, each on its own — and what a
 * release past either least size minimizes is the corner's entry for the
 * ways the two points are past on, laid with them.
 */
import type { CornerAsk } from "../../ipc/generated/arrangement/CornerAsk";
import type { CornerPast } from "../../ipc/generated/arrangement/CornerPast";
import type { CornerTrack } from "../../ipc/generated/arrangement/CornerTrack";
import type { Frame } from "../../ipc/generated/arrangement/Frame";
import type { Intent } from "../../ipc/generated/arrangement/Intent";
import type { Axis } from "../../ipc/generated/arrangement/Axis";
import type { Toward } from "../../ipc/generated/arrangement/Toward";
import type { Track } from "../../ipc/generated/arrangement/Track";
import type { TrackAsk } from "../../ipc/generated/arrangement/TrackAsk";
import type { Way } from "../../ipc/generated/arrangement/Way";
import type { Grid } from "../../ipc/generated/terminal/Grid";
import { gridText, leastText, pastText, stopText } from "../arrangementWords";

/** What the boundary's place is: free with the cursor; held by the stop;
 * held where its split or its pair stands in equal shares; at the side's
 * least size; or past it, where a release minimizes the side. */
export type TrackMark = "free" | "stop" | "equal" | "least" | "past";

/** A point of a track. */
export interface TrackPoint {
  /** The boundary's travel from the press, px: negative toward the part
   * before the divider, positive toward the part after it. */
  by: number;
  /** The way the cursor went: toward the part before the divider, after
   * it, or neither — at the press. */
  way: "before" | "after" | null;
  mark: TrackMark;
}

/** The point of `track` the cursor `travel` px from the press stands at,
 * along the track's axis: the way by the travel's sign; on it, the piece
 * the travel is on — the last one starting at or before it — the boundary
 * no further than the side's least size. */
export function trackPoint(track: Track, travel: number): TrackPoint {
  if (travel === 0) return { by: 0, way: null, mark: track.before.equal.includes(0) || track.after.equal.includes(0) ? "equal" : "free" };
  const way = travel < 0 ? "before" : "after";
  const on = track[way];
  const d = Math.abs(travel);
  const piece = on.pieces.reduce((found, next) => (next.from <= d ? next : found), on.pieces[0]);
  const boundary = Math.min(piece.at + piece.rate * (d - piece.from), on.least);
  // 0 − b, not −b: a boundary held at the press stands at 0, not at −0.
  return { by: way === "before" ? 0 - boundary : boundary, way, mark: markOf(on, d, boundary) };
}

/** The mark of the point `on` a way where the cursor's travel is `d` and
 * the boundary's `boundary`. */
function markOf(on: Way, d: number, boundary: number): TrackMark {
  if (d >= on.past) return "past";
  if (boundary === on.least) return "least";
  if (boundary === on.stop) return "stop";
  if (on.equal.includes(boundary)) return "equal";
  return "free";
}

/** What a release `travel` px from the press asks of the team's shape, on
 * the divider whose `track` was laid for `asked`: at a point past a way's
 * least size, the members of that way's side minimized as the machine's
 * step; anywhere else, the divider resized by the boundary's travel. */
export function releaseIntent(track: Track, asked: TrackAsk, travel: number): Intent {
  const point = trackPoint(track, travel);
  return point.mark === "past" && point.way !== null
    ? { kind: "gestureMinimized", panes: track[point.way].side }
    : { kind: "resize", track: asked, by: point.by };
}

/** What a tile of the press's picture says at a point of the gesture. */
export interface GestureTile {
  pane: string;
  /** What its label says: its size — "130×52" — over the lines under it,
   * each only when it has one. A tile the gesture does not size has no
   * size; a line is the stop's or the least size's, on a tile they are of
   * — one for each boundary of a corner whose mark it is of — or what a
   * release past the least size minimizes, on the first tile it does.
   * Empty when it says nothing. */
  text: string;
  /** Dimmed: a release here minimizes it. */
  dim: boolean;
}

/** A label's text: its `size`, then its `lines`, each on a line of its own
 * and only when it has one. */
const labelText = (size: string | null, ...lines: (string | null)[]): string => [size, ...lines].filter((said) => said !== null).join("\n");

/**
 * What each tile of the press's picture says at `point` of `track`: the
 * tiles the gesture moves, in the deck's order, then the rest of the
 * picture, in the deck's order — the frame left after a release past the
 * way after the divider holds every tile but those the gesture moves that
 * way.
 *
 * - A moving tile is sized by its grid at the boundary's travel.
 * - At the stop and at the least size, each tile the way's mark is of says
 *   so, with its own count along the axis.
 * - Past the least size, the way's side is dimmed, the first of it in the
 *   deck's order says what a release minimizes, and every tile that stays
 *   is sized as the frame `after` that way's minimize counts it.
 *
 * A pane is named by `nameOf`, or null when there is none to give.
 */
export function gestureView(
  track: Track,
  point: TrackPoint,
  after: { before: Frame; after: Frame },
  nameOf: (paneId: string) => string | null,
): GestureTile[] {
  const moving = track.grids.map((tile) => tile.pane);
  const rest = after.after.tiles.map((tile) => tile.pane).filter((pane) => !moving.includes(pane));
  const way = point.way === null ? null : track[point.way];
  const left = point.way !== null && point.mark === "past" ? after[point.way] : null;
  return [...moving, ...rest].map((pane) => {
    const said = (size: string | null, line: string | null, dim: boolean): GestureTile => ({ pane, text: labelText(size, line), dim });
    const grid = gridAt(track, pane, point.by);
    const shown = grid === null ? null : gridText(grid);
    if (way === null) return said(shown, null, false);
    if (left !== null) {
      if (way.side.includes(pane)) return said(shown, pane === way.side[0] ? pastText(way.side, nameOf) : null, true);
      return said(cellsText(left, pane), null, false);
    }
    return said(shown, heldText(track, point, pane, grid), false);
  });
}

/** The size the frame left after a minimize counts the tile of `pane` at;
 * null when it did not count it, or gives it no tile. */
function cellsText(left: Frame, pane: string): string | null {
  const cells = left.tiles.find((tile) => tile.pane === pane)?.cells;
  return cells === undefined ? null : gridText(cells.grid);
}

/** The line the tile of `pane`, holding `grid` on `track`, says at `point`
 * of it: the mark's, with its own count along the track's axis, on a tile
 * the way's mark is of; null on any other, and at the press. */
function heldText(track: Track, point: TrackPoint, pane: string, grid: Grid | null): string | null {
  if (point.way === null || grid === null || !track[point.way].holders.includes(pane)) return null;
  return markText(track, point.mark, grid);
}

/** The grid the moving tile of `pane` holds with the boundary `by` px from
 * the press: the last of its grids from at or before `by`. Null for a tile
 * the gesture does not move. */
function gridAt(track: Track, pane: string, by: number): Grid | null {
  const grids = track.grids.find((tile) => tile.pane === pane)?.grids;
  if (grids === undefined || grids.length === 0) return null;
  return grids.reduce((held, next) => (next.from <= by ? next : held), grids[0]).grid;
}

/** The line a tile holding `grid` says at a point marked `mark`, its count
 * along the track's axis: the stop's, the least size's, or none. */
function markText(track: Track, mark: TrackMark, grid: Grid): string | null {
  const n = track.axis === "across" ? grid.cols : grid.rows;
  switch (mark) {
    case "stop":
      return stopText(track.axis, n);
    case "least":
      return leastText(track.axis, n);
    case "free":
    case "equal":
    case "past":
      return null;
  }
}

/** Which of a gesture's lines are lit, by their axis: those that stand
 * where their split or their pair is in equal shares — a release there
 * lands them so. */
export type LitLines = Record<Axis, boolean>;

/** The lines of a divider's gesture lit at `point` of its `track`: those of
 * the track's axis, while the point is held in equal shares. */
export function dividerLit(track: Track, point: TrackPoint): LitLines {
  return { across: false, down: false, [track.axis]: point.mark === "equal" };
}

/** The lines of a corner's gesture lit at `point`: each boundary's, while
 * its own point is held in equal shares. */
export function cornerLit(point: CornerPoint): LitLines {
  return { across: point.across.mark === "equal", down: point.down.mark === "equal" };
}

/** The cursor's travel from the press, px: `x` across the stage, `y` down
 * it. */
export interface Travel {
  x: number;
  y: number;
}

/** A point of a corner's gesture: each boundary's point on its own track —
 * the vertical one's (`across`), the horizontal one's (`down`). */
export interface CornerPoint {
  across: TrackPoint;
  down: TrackPoint;
}

/** The point of `corner` the cursor `travel` from the press stands at: its
 * travel across on the vertical boundary's track, its travel down on the
 * horizontal one's — each on its own, whatever the other's travel. */
export function cornerPoint(corner: CornerTrack, travel: Travel): CornerPoint {
  return { across: trackPoint(corner.across, travel.x), down: trackPoint(corner.down, travel.y) };
}

/** The way a boundary's `point` is past its least size on; null when it is
 * not past. */
const pastWay = (point: TrackPoint): Toward | null => (point.mark === "past" ? point.way : null);

/** The entry of `corner.past` a release at `point` takes: the one whose way
 * of each boundary is the way the point is past on, none where it is not.
 * Null while neither boundary is past. */
export function cornerPast(corner: CornerTrack, point: CornerPoint): CornerPast | null {
  const across = pastWay(point.across);
  const down = pastWay(point.down);
  if (across === null && down === null) return null;
  return corner.past.find((entry) => entry.across === across && entry.down === down) ?? null;
}

/** What a release `travel` from the press asks of the team's shape, on the
 * corner whose tracks were laid for `asked`: past either least size, the
 * members of the corner's entry for it minimized as the machine's step;
 * anywhere else, both boundaries resized, each by its own travel. */
export function cornerReleaseIntent(corner: CornerTrack, asked: CornerAsk, travel: Travel): Intent {
  const point = cornerPoint(corner, travel);
  const past = cornerPast(corner, point);
  return past !== null
    ? { kind: "gestureMinimized", panes: past.side }
    : { kind: "resizeCorner", corner: asked, by: { across: point.across.by, down: point.down.by } };
}

/**
 * What each tile of the press's picture `shown` says at `point` of
 * `corner`, in the deck's order.
 *
 * - A tile either boundary moves is sized by its grids at the boundaries'
 *   travel: its columns by the vertical boundary's track, its rows by the
 *   horizontal one's — each track counting the other axis as at the press,
 *   a tile only one moves is sized by that one alone.
 * - At a stop or a least size, each tile the mark of either way is of says
 *   so, with its own count along that boundary's axis — a tile both marks
 *   are of says both, its columns first.
 * - Past either least size, the side of the corner's entry for it is
 *   dimmed, the first of it in the deck's order says what a release
 *   minimizes, and every tile that stays is sized as the frame left after
 *   that minimize counts it: `after`, one frame for each entry of
 *   `corner.past`, in its order.
 *
 * A pane is named by `nameOf`, or null when there is none to give.
 */
export function cornerView(
  corner: CornerTrack,
  point: CornerPoint,
  shown: Frame,
  after: readonly Frame[],
  nameOf: (paneId: string) => string | null,
): GestureTile[] {
  const past = cornerPast(corner, point);
  // The frame of the entry's own place in `corner.past`.
  const left = past === null ? undefined : after.find((_, k) => corner.past[k] === past);
  return shown.tiles.map(({ pane }) => {
    const gx = gridAt(corner.across, pane, point.across.by);
    const gy = gridAt(corner.down, pane, point.down.by);
    const either = gx ?? gy;
    const size = either === null ? null : gridText({ cols: either.cols, rows: (gy ?? either).rows });
    if (past !== null) {
      if (past.side.includes(pane)) return { pane, text: labelText(size, pane === past.side[0] ? pastText(past.side, nameOf) : null), dim: true };
      return { pane, text: labelText(left === undefined ? null : cellsText(left, pane)), dim: false };
    }
    const lines = [heldText(corner.across, point.across, pane, gx), heldText(corner.down, point.down, pane, gy)];
    return { pane, text: labelText(size, ...lines), dim: false };
  });
}
