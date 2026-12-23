const TOOLTIP_GAP = 6;
const VIEWPORT_MARGIN = 8;

export interface TooltipPosition {
  top: number;
  left: number;
  maxHeight: number;
}

export interface TooltipPlacementInput {
  /** `right` is optional: point anchors (the burn cursor) have none, and
   * centering falls back to the left edge — correct for a point. */
  anchorRect: Pick<DOMRect, "top" | "bottom" | "left"> & { right?: number };
  tooltipWidth: number;
  tooltipHeight: number;
  viewportWidth: number;
  viewportHeight: number;
  /** Horizontal anchoring: `start` aligns the layer's left edge with the
   * anchor's (details cards), `center` centers it on the anchor (the
   * weeks bar). Both obey the viewport clamp. */
  align?: "start" | "center";
  /** A panel the anchor is in: the layer stands to the left of it, level
   * with the anchor, where there is room for it whole. */
  beside?: Pick<DOMRect, "left"> | null;
  /** The layer scrolls what does not fit: it never covers its anchor, and is
   * as high as the room on its side of it, the roomier one if it fits on
   * neither. */
  scrolls?: boolean;
}

/** Whether an anchor that stood at `was` has gone from there: moved clear of
 * it, or, with no box left, hidden. One that shifts in its line has not. */
export function hasGone(was: Pick<DOMRect, "top" | "bottom" | "left" | "right">, now: typeof was): boolean {
  return now.left > was.right || now.right < was.left || now.top > was.bottom || now.bottom < was.top;
}

/** THE placement rule for every anchored hover layer: beside the panel it
 * was given, when there is room; else above when the
 * MEASURED height fits, otherwise below; clamped to the viewport on both
 * axes; height capped; landed on WHOLE pixels — a layer on a half-pixel
 * blurs its text. */
export function calculateTooltipPosition({
  anchorRect,
  tooltipWidth,
  tooltipHeight,
  viewportWidth,
  viewportHeight,
  align = "start",
  beside = null,
  scrolls = false,
}: TooltipPlacementInput): TooltipPosition {
  const maxWidth = Math.max(0, viewportWidth - VIEWPORT_MARGIN * 2);
  const maxHeight = Math.max(0, viewportHeight - VIEWPORT_MARGIN * 2);
  const renderedWidth = Math.min(Math.max(0, tooltipWidth), maxWidth);
  const renderedHeight = Math.min(Math.max(0, tooltipHeight), maxHeight);
  const besideLeft = beside === null ? null : beside.left - TOOLTIP_GAP - renderedWidth;
  if (besideLeft !== null && besideLeft >= VIEWPORT_MARGIN) {
    const top = Math.min(anchorRect.top, viewportHeight - renderedHeight - VIEWPORT_MARGIN);
    return { top: Math.round(Math.max(VIEWPORT_MARGIN, top)), left: Math.round(besideLeft), maxHeight };
  }
  const desiredLeft =
    align === "center"
      ? (anchorRect.left + (anchorRect.right ?? anchorRect.left)) / 2 -
        renderedWidth / 2
      : anchorRect.left;
  const left = Math.max(
    VIEWPORT_MARGIN,
    Math.min(desiredLeft, viewportWidth - renderedWidth - VIEWPORT_MARGIN),
  );
  const above = anchorRect.top - TOOLTIP_GAP - renderedHeight;
  if (scrolls) {
    const roomAbove = anchorRect.top - TOOLTIP_GAP - VIEWPORT_MARGIN;
    const roomBelow = viewportHeight - VIEWPORT_MARGIN - anchorRect.bottom - TOOLTIP_GAP;
    const stands = renderedHeight <= roomAbove || (renderedHeight > roomBelow && roomAbove > roomBelow) ? "above" : "below";
    const room = Math.max(0, Math.floor(stands === "above" ? roomAbove : roomBelow));
    return {
      top: Math.round(stands === "above" ? Math.max(VIEWPORT_MARGIN, above) : anchorRect.bottom + TOOLTIP_GAP),
      left: Math.round(left),
      maxHeight: room,
    };
  }
  const top =
    above >= VIEWPORT_MARGIN
      ? above
      : Math.min(
          viewportHeight - renderedHeight - VIEWPORT_MARGIN,
          anchorRect.bottom + TOOLTIP_GAP,
        );

  return {
    top: Math.round(Math.max(VIEWPORT_MARGIN, top)),
    left: Math.round(left),
    maxHeight,
  };
}
