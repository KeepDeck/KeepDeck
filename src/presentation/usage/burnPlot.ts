import type { BurnValue } from "../../ipc/generated/limits/BurnValue";
import type { WindowStanding } from "../../ipc/generated/limits/WindowStanding";
import { urgencyLevel, type LimitLevel } from "./limitWindows";

/**
 * The panel's sparkline: where a window's readings and its pace stand in the
 * plot. Its width runs over what was seen — from the first reading of the
 * present run to now, or to where the pace ends — so the line always fills
 * the plot; over the window's own length it was a speck in an empty frame.
 *
 * Its height is the highest value with some room, not the limit: twenty
 * pixels answer "is this rising", and the percentage beside them carries the
 * level. A line that reaches 100 is drawn against 100.
 */

export interface BurnPoint extends BurnValue {
  /** Its place in the plot, 0–1, from the left and from the bottom. */
  x: number;
  y: number;
}

export interface BurnGeometry {
  observed: BurnPoint[];
  /** From the newest reading to where the pace ends; null without a pace. */
  projected: [BurnPoint, BurnPoint] | null;
  /** Where the line meets the limit, in the colour of its urgency; null when
   * it does not before the reset. */
  out: { x: number; y: number; level: LimitLevel } | null;
}

const clamp01 = (value: number) => Math.min(1, Math.max(0, value));

/** Null for a window that is over, and for fewer than two readings: one
 * alone is no curve. */
export function burnPlot({ over, observed, paceEnds, forecast }: WindowStanding, now: number): BurnGeometry | null {
  const [first] = observed;
  const newest = observed[observed.length - 1];
  if (over || first === undefined || newest === undefined || first === newest) return null;
  const until = paceEnds?.at ?? now;
  if (until <= first.at) return null;
  const top = ceiling(Math.max(paceEnds?.usedPct ?? 0, ...observed.map((value) => value.usedPct)));
  const point = (value: BurnValue): BurnPoint => ({
    ...value,
    x: clamp01((value.at - first.at) / (until - first.at)),
    y: clamp01(value.usedPct / top),
  });
  const end = paceEnds === null ? null : point(paceEnds);
  return {
    observed: observed.map(point),
    projected: end === null ? null : [point(newest), end],
    out: end !== null && forecast.kind === "out" ? { x: end.x, y: end.y, level: urgencyLevel(forecast.urgency) } : null,
  };
}

/** The percentage the plot's top stands for. */
function ceiling(peak: number): number {
  return peak >= 99.5 ? 100 : Math.min(100, Math.max(10, Math.ceil(peak * 1.25)));
}
