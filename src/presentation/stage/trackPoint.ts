/**
 * A divider's gesture as the stage follows it: the point of the divider's
 * track the cursor stands at, and what each tile of the press's picture
 * says there. The track is laid once, at the press, by the arrangement's
 * gesture (`arrangement_track`): the stop, the least size and how far past
 * it a release minimizes are in it as travel. Here the cursor's travel is
 * only looked up on it — no number of those rules is written on the page —
 * so where the boundary stands is a function of where the cursor is, and
 * going back retraces the way.
 */
import type { Frame } from "../../ipc/generated/arrangement/Frame";
import type { Intent } from "../../ipc/generated/arrangement/Intent";
import type { Track } from "../../ipc/generated/arrangement/Track";
import type { TrackAsk } from "../../ipc/generated/arrangement/TrackAsk";
import type { Way } from "../../ipc/generated/arrangement/Way";
import type { Grid } from "../../ipc/generated/terminal/Grid";
import { gridText, leastText, pastText, stopText } from "../arrangementWords";

/** What the boundary's place is: free with the cursor; held by the stop;
 * at the side's least size; or past it, where a release minimizes the
 * side. */
export type TrackMark = "free" | "stop" | "least" | "past";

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
  if (travel === 0) return { by: 0, way: null, mark: "free" };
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
  /** What its label says: its size — "130×52" — over the line under it,
   * each only when it has one. A tile the gesture does not size has no
   * size; the line is the stop's or the least size's, on a tile they are
   * of, or what a release past the least size minimizes, on the first tile
   * it does. Empty when it says neither. */
  text: string;
  /** Dimmed: a release here minimizes it. */
  dim: boolean;
}

/** A label's text: its `size`, then its `line`, each on a line of its own
 * and only when it has one. */
const labelText = (size: string | null, line: string | null): string => [size, line].filter((said) => said !== null).join("\n");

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
      const cells = left.tiles.find((tile) => tile.pane === pane)?.cells;
      return said(cells === undefined ? null : gridText(cells.grid), null, false);
    }
    const held = grid !== null && way.holders.includes(pane);
    return said(shown, held ? markText(track, point.mark, grid) : null, false);
  });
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
    case "past":
      return null;
  }
}
