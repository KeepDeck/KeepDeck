/** The page's layers that blur the page under them: a dialog's backdrop
 * and a peek. */
export const SCRIMS = ".modal-overlay, .peek";

/** The declarations a scrim blurs the page under it by: WebKit's own
 * name, and the standard one — each scrim computes both. */
export const SCRIM_FILTERS = ["-webkit-backdrop-filter", "backdrop-filter"] as const;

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
