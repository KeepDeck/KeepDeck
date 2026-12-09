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

/** A blur in a computed filter list, its radius a length in px. */
const BLUR = /\bblur\(\s*(\d+(?:\.\d+)?|\.\d+)px\s*\)/g;

/**
 * The blur, in CSS px, the terminals show under the scrims shown now, from
 * the filters each scrim blurs the page by, as it computes them: the
 * largest radius — the display blurs every terminal by one — and 0, sharp,
 * while none shows or none blurs by a length.
 */
export function blurOf(filters: readonly string[]): number {
  let blur = 0;
  for (const filter of filters) {
    for (const [, radius] of filter.matchAll(BLUR)) blur = Math.max(blur, Number(radius));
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
