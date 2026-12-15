/**
 * The box the page's shell stands in.
 *
 * The window's machine reads its web view's size in points, to the fraction;
 * the page is told its viewport in whole CSS px, and a CSS px is a point (the
 * page has no zoom). While the window is settled and the viewport is within
 * a px of the view on both axes, the shell stands in the view itself: a view
 * that ends on half a point stands as it is, and a viewport that lags the
 * view by less than a px moves nothing. Otherwise — the window not settled,
 * not built, or the viewport a px or more away, as at the start of a live
 * resize — the shell follows the viewport in the same frame.
 *
 * What is measured in a shell standing in the view of the settled window
 * `n` is that window's: the box says which.
 */
import type { Size } from "../../ipc/generated/window/Size";
import type { WindowPhase } from "../../ipc/generated/window/WindowPhase";

/** The shell's box: the view of the settled window `n`, or the viewport. */
export type ShellBox = { kind: "view"; width: number; height: number; n: number } | { kind: "viewport" };

/** How near the viewport is to the view, on each axis, for the shell to
 * stand in the view: less than one CSS px. */
const NEAR_PX = 1;

/** The box the shell stands in, the window in `phase` — none heard yet —
 * and the page's `viewport` in CSS px. */
export function shellBox(phase: WindowPhase | null, viewport: Size): ShellBox {
  const view = phase?.settled ? phase.view : null;
  if (phase === null || view === null) return { kind: "viewport" };
  const near = (told: number, read: number) => Math.abs(told - read) < NEAR_PX;
  if (!near(viewport.width, view.width) || !near(viewport.height, view.height)) return { kind: "viewport" };
  return { kind: "view", width: view.width, height: view.height, n: phase.n };
}
