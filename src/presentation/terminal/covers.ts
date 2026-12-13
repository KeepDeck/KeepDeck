import type { CssRect } from "../../ipc/generated/terminal/CssRect";

/** The page's layers that blur the page under them: a dialog's backdrop
 * and a peek. */
export const SCRIMS = ".modal-overlay, .peek";

/** The declarations a scrim blurs the page under it by: WebKit's own
 * name, and the standard one — each scrim computes both. */
export const SCRIM_FILTERS = ["-webkit-backdrop-filter", "backdrop-filter"] as const;

/** The stage the panes lie on. */
export const STAGE = ".deck__stage";

/** The dock while it floats over the stage. */
export const FLOATING = ".dock--floating";

/** The dock while it stands docked: a column beside the stage, which takes
 * its width from the stage. */
export const DOCKED = `.dock:not(${FLOATING})`;

/** The dock's floor: the layer that paints the dock's surface under what
 * the dock holds. */
export const FLOOR = ".dock__floor";

/** A blur in a computed filter list, its radius a length in px. */
const BLUR = /\bblur\(\s*(\d+(?:\.\d+)?|\.\d+)px\s*\)/g;

/** A scrim as the page measured it in one frame: how many boxes it has —
 * none while it, or an overlay it is in, is hidden — and the filters it
 * blurs the page under it by, as it computes them. */
export interface MeasuredScrim {
  boxes: number;
  filters: readonly string[];
}

/**
 * The blur, in CSS px, the terminals show under the scrims as the page
 * measured them: the largest radius a scrim shown blurs the page by — the
 * display blurs every terminal by one — and 0, sharp, while none shows or
 * none blurs by a length. A scrim with no box shows nothing.
 */
export function blurOf(scrims: readonly MeasuredScrim[]): number {
  let blur = 0;
  for (const { boxes, filters } of scrims) {
    if (boxes === 0) continue;
    for (const filter of filters) {
      for (const [, radius] of filter.matchAll(BLUR)) blur = Math.max(blur, Number(radius));
    }
  }
  return blur;
}

/** What the floating dock leaves of the stage: the part of it that
 * `shows`, and the stage's `clip-path` that cuts the rest off — none, "",
 * while no dock covers any of it. */
export interface StageCut {
  shows: CssRect;
  clipPath: string;
}

/** What one hole shows of itself on a cut stage: all of it (`null`), the
 * part the dock leaves, or none of it. */
export type HoleCut = CssRect | null | "hidden";

/** `a`'s part inside `b`, if they overlap at all. */
function overlap(a: CssRect, b: CssRect): CssRect | null {
  const x = Math.max(a.x, b.x);
  const y = Math.max(a.y, b.y);
  const width = Math.min(a.x + a.width, b.x + b.width) - x;
  const height = Math.min(a.y + a.height, b.y + b.height) - y;
  return width > 0 && height > 0 ? { x, y, width, height } : null;
}

/**
 * What the floating dock `dock` — its border box, if one floats — leaves of
 * `stage`: the stage up to the dock's left edge, and the stage cut there.
 * The dock's shadow is its own paint over the stage, and cuts nothing.
 */
export function stageCut(stage: CssRect, dock: CssRect | null): StageCut {
  if (dock === null || overlap(stage, dock) === null) return { shows: stage, clipPath: "" };
  const edge = Math.max(dock.x, stage.x);
  const covered = stage.x + stage.width - edge;
  return { shows: { ...stage, width: edge - stage.x }, clipPath: `inset(0px ${covered}px 0px 0px)` };
}

/** What `hole`, on the stage, shows of itself where `cut` cuts the stage. */
export function holeCut(hole: CssRect, cut: StageCut): HoleCut {
  const { shows } = cut;
  const inside = hole.x >= shows.x && hole.y >= shows.y && hole.x + hole.width <= shows.x + shows.width && hole.y + hole.height <= shows.y + shows.height;
  if (inside) return null;
  return overlap(hole, shows) ?? "hidden";
}

/** `x y` of a polygon's vertex, in px. */
const vertex = (x: number, y: number): string => `${x}px ${y}px`;

/**
 * The dock's floor's `clip-path` that cuts it where `holes` — the boxes of
 * the terminals shown in the dock — lie over `floor`, its box, each from the
 * viewport's top-left: none, "", while no hole lies over it. Else one
 * even-odd polygon in the floor's own coordinates: the floor's box, then
 * each hole's box clamped to the floor, each contour going out from the
 * floor's corner and back to it, so the floor paints all of itself but
 * where a terminal shows.
 */
export function floorCut(floor: CssRect, holes: readonly CssRect[]): string {
  const contours: string[] = [];
  for (const hole of holes) {
    const part = overlap(hole, floor);
    if (part === null) continue;
    const [left, top] = [part.x - floor.x, part.y - floor.y];
    const [right, bottom] = [left + part.width, top + part.height];
    contours.push([vertex(left, top), vertex(right, top), vertex(right, bottom), vertex(left, bottom), vertex(left, top), vertex(0, 0)].join(", "));
  }
  if (contours.length === 0) return "";
  const box = [vertex(0, 0), vertex(floor.width, 0), vertex(floor.width, floor.height), vertex(0, floor.height), vertex(0, 0)].join(", ");
  return `polygon(evenodd, ${[box, ...contours].join(", ")})`;
}
