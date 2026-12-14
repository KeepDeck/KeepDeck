/**
 * Where a point dropped on the stage lands: the pane under a file dropped
 * from Finder or dragged from a plugin's tree — the pane half of what
 * `domain/deck/stripDnd.ts` does for the workspace strip — and the zone a
 * tile moved by its header is aimed at, with what its preview draws there.
 *
 * Pure: the DOM read feeding it lives in `app/dragDrop.ts`. A move's zones,
 * and what a release in each lands, are the arrangement's
 * (`arrangement_zones`): laid in px of the grid's box by the numbers its CSS
 * draws the tiles with, so here a point is only looked up on them — no rule
 * of where a zone lies or what it does is written on the page.
 */
import type { BoxRect } from "../../ipc/generated/arrangement/BoxRect";
import type { Frame } from "../../ipc/generated/arrangement/Frame";
import type { How } from "../../ipc/generated/arrangement/How";
import type { Lands } from "../../ipc/generated/arrangement/Lands";
import type { Zones } from "../../ipc/generated/arrangement/Zones";
import { gridText, MOVE_WORDS } from "../arrangementWords";

/** A rectangle in viewport CSS pixels. */
export interface Rect {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

export interface PaneRect {
  id: string;
  rect: Rect;
}

/**
 * What a drop point can land on, in ONE value so both halves are read from the
 * same layout: the panes that can receive it, and the chrome lying over them.
 *
 * `blockers` exists because the dock can float (settings → Dock): it covers
 * panes instead of taking a column beside them, and a rect the user cannot see
 * through must not pass a drop to the pane underneath it. Docked, the list is
 * empty and the hit-test is exactly what it always was.
 */
export interface DropSurface {
  panes: PaneRect[];
  blockers: Rect[];
}

/** Whether the point is in `rect`: on its left or top edge it is, on its
 * right or bottom edge it is not — that edge is the next rect's. The one
 * rule of a point in a rect, for a pane and for a zone alike. */
function contains(rect: Rect, x: number, y: number): boolean {
  return x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom;
}

/** Whether a surface over the stage covers the point: then what lies under
 * it is not where the point lands. */
function covered(blockers: readonly Rect[], x: number, y: number): boolean {
  return blockers.some((rect) => contains(rect, x, y));
}

/**
 * The id of the pane at the point (viewport CSS pixels), or null — for a point
 * over no pane, and for one over chrome that covers a pane. Panes don't
 * overlap, so the first containing rect wins. Pure (the surface is passed in)
 * so the geometry is testable without real layout — the only un-coverable
 * piece is reading it (`app/dragDrop.collectDropSurface`).
 */
export function paneAtPoint(
  x: number,
  y: number,
  surface: DropSurface,
): string | null {
  if (covered(surface.blockers, x, y)) return null;
  for (const { id, rect } of surface.panes) {
    if (contains(rect, x, y)) return id;
  }
  return null;
}

/** Where a tile moved by its header is aimed: the tile of `target`, `how`
 * a release there moves the source, and what it `lands`. */
export interface MoveAim {
  target: string;
  how: How;
  lands: Lands;
}

/**
 * The zone of `zones` under `point`, or null. `point` and the `blockers`
 * covering the stage are in viewport CSS px; `boxAt` is where the grid's
 * box (`.deck__grid`) starts in the viewport, so the point is looked up in
 * px of the box, where the zones lie. A point a surface covers aims at
 * nothing, whatever lies under it; any other is aimed at the first zone
 * that holds it. The tile moved, the gaps and the padding of the grid, and
 * all that lies off the box — the tray, the bar, the strip, the dock — have
 * no zone, so a point there aims at nothing by itself.
 */
export function moveAim(
  zones: Zones,
  point: { x: number; y: number },
  boxAt: { left: number; top: number },
  blockers: readonly Rect[],
): MoveAim | null {
  if (covered(blockers, point.x, point.y)) return null;
  const x = point.x - boxAt.left;
  const y = point.y - boxAt.top;
  for (const target of zones.targets) {
    for (const zone of target.zones) {
      if (zone.rects.some((rect) => contains(rect, x, y))) return { target: target.pane, how: zone.how, lands: zone.lands };
    }
  }
  return null;
}

/** Whether the tile of `pane` may be moved by its header on the stage
 * `frame` lays: it stands on a tile there, and another tile stands beside
 * it to move it to — none while a member is maximized, nor on a team of
 * one. */
export function movable(frame: Frame, pane: string): boolean {
  return frame.tiles.length > 1 && frame.tiles.some((tile) => tile.pane === pane);
}

/** A tile a release lays anew, as the preview outlines it: where it lands
 * (`rect`, in px of the grid's box), what it says there — its name and the
 * grid it holds there — and whether it is the tile moved (`source`). */
export interface DropOutline {
  key: string;
  rect: BoxRect;
  text: string;
  source: boolean;
}

/** What a move's preview draws over the stage, in px of the grid's box:
 * the tile moved, dimmed (`dim`); each tile a release lays anew, outlined
 * where it lands; or the target a release has no room on, with why. */
export interface DropPreviewView {
  dim: BoxRect;
  outlines: DropOutline[];
  noRoom: { rect: BoxRect; text: string } | null;
}

/**
 * What a move's preview draws while it is aimed at `aim`: the tile moved is
 * always dimmed; a release that moves outlines each tile it lays anew, the
 * moved one too, named by `nameOf` with the grid it holds there — "impl-2
 * 33×15"; one with no room marks its target so, and outlines nothing; one
 * that stays, or no aim, draws the dimmed tile alone.
 */
export function dropPreview(zones: Zones, aim: MoveAim | null, nameOf: (paneId: string) => string): DropPreviewView {
  const view: DropPreviewView = { dim: zones.sourceTile, outlines: [], noRoom: null };
  if (aim === null) return view;
  switch (aim.lands.kind) {
    case "moves":
      return {
        ...view,
        outlines: aim.lands.tiles.map((tile) => ({
          key: tile.pane,
          rect: tile.rect,
          text: `${nameOf(tile.pane)} ${gridText(tile.grid)}`,
          source: tile.pane === zones.source,
        })),
      };
    case "noRoom": {
      const target = zones.targets.find((tile) => tile.pane === aim.target);
      return target === undefined ? view : { ...view, noRoom: { rect: target.tile, text: MOVE_WORDS.noRoom } };
    }
    case "stays":
      return view;
  }
}
