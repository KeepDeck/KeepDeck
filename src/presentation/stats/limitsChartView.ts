import { formatMoment, formatStep } from "../format";
import { formatPct, formatTokens } from "../usage/format";
import type { BurnValue } from "../../ipc/generated/limits/BurnValue";
import type { WindowStanding } from "../../ipc/generated/limits/WindowStanding";
import type { UsageStepLength } from "../../ipc/generated/usage/UsageStepLength";
import { burnTooltipView, type BurnInspectionGeometry, type BurnInspectionSample, type BurnTooltipView } from "../usage/burnInspection";
import type { BurnPoint } from "../usage/burnPlot";
import { urgencyLevel } from "../usage/limitWindows";
import { toned } from "../usage/limitWords";
import { nextStep, stepStart } from "./calendar";
import { windowSteps, type LimitRow, type Span } from "./limitRows";

/**
 * The Limits card's chart, settled: one window on its own clock — x runs
 * from the window's start (0) to its reset (1) — with the provider's
 * percent over it and where the pace takes it, named at the end of the
 * dashed line; this machine's usage per calendar day (per hour in a short
 * window) is said by the hover card, not drawn. Every instant it shows is
 * named on the reader's calendar: the start, the reset, now, and each day —
 * a curve without them said nothing about when (user, 2026-11-15). Only the
 * current window: the earlier ones answered nothing the reader asked for.
 */

/** A point on the window's clock: `x` 0–1, `pct` the provider's percent. */
export interface ChartPoint {
  x: number;
  pct: number;
}

/** Where a name stands from the point or the line it names. */
type Side = "after" | "before";

export interface LimitsChartView {
  /** The window's start and reset, named. */
  start: string;
  end: string;
  /** Its name goes after the line, or before it in the right part of the plot;
   * `low`, at the line's foot, where another name has its place at the top. */
  now: { x: number; label: string; side: Side; low: boolean };
  /** Local midnights (or hours) inside the window. */
  grid: number[];
  /** A label per day (or hour) wide enough to carry one, at its middle. */
  ticks: { x: number; label: string }[];
  /** This window's readings and where the pace takes them, on the
   * window's clock (x 0–1, y the percent's share of the limit) — what the
   * lines are drawn from and what the pointer inspects. `end` is where the
   * dashed line stops, named: the limit and when it is reached, or what is
   * left at the reset — the forecast, said on the chart. */
  current: {
    geometry: BurnInspectionGeometry;
    end: (ChartPoint & { label: string; className?: string; side: Side; below: boolean }) | null;
    /** Said beside the only reading the window has so far, so one dot does
     * not read as a line that failed to draw. */
    lone: (ChartPoint & { label: string; side: Side }) | null;
  };
  /** What this machine used per day (per hour in a short window), as the
   * hover card says it of the step under the point — never drawn: the user
   * wants no usage bars on Limits (2026-11-15). On the clock of the window
   * as it was asked for, seconds from the one drawn at most times. None
   * while the machine used nothing in the window. */
  usage: { x0: number; x1: number; note: string }[];
  /** Read in place of the drawing. */
  summary: string;
}

const clamp01 = (value: number) => Math.min(1, Math.max(0, value));

/** A point above this many percent is named in the strip at the plot's top
 * where now has its name. */
const TOP_STRIP_PCT = 70;

/** How close two points can be, as a share of a narrow plot, for their names
 * to meet: on one side of both a name's own width, and twice that where both
 * stand between their points. */
const NAMES_MEET = { sameSide: 0.25, between: 0.5 };

/** Said of a window with a single report so far. */
const LONE = "1 report so far";

/** Null when the window has no span to lay a clock on. */
export function limitsChartView(row: LimitRow, now: number): LimitsChartView | null {
  const { span, window } = row;
  if (span === null) return null;
  const length = span.to - span.from;
  const x = (at: number) => clamp01((at - span.from) / length);
  const steps = windowSteps(span);
  // The clock begins with the window. A provider can refill one before its
  // time, and the run told of then still holds readings of the one before:
  // at the plot's edge they drew a fall that never was in this window.
  const observed = window.observed.filter(({ at }) => at >= span.from);
  const { paceEnds } = window;
  const newest = observed[observed.length - 1];
  const lone = observed.length <= 1;
  // The account's reading is this window's, so it stands no earlier than
  // the window's start: a poll sent before a reset and answered after it
  // carries the new window's figure under the old window's clock.
  const readAt = Math.max(window.readAt, span.from);
  const reading = ({ at, usedPct }: BurnValue): BurnPoint => ({ x: x(at), y: usedPct / 100, at, usedPct });
  const alone = lone ? { x: x(readAt), pct: window.usedPct, label: LONE, side: x(readAt) > 0.6 ? ("before" as const) : ("after" as const) } : null;
  const end = lone ? null : forecastEnd(window, x, now);
  const nowSide = x(now) > 0.6 ? "before" : "after";
  return {
    start: `started ${formatStep(span.from, "hour", "long")}`,
    end: `resets ${formatStep(span.to, "hour", "long")}`,
    now: {
      x: x(now),
      label: `now · ${formatStep(now, "hour", steps === "day" ? "long" : "short")}`,
      side: nowSide,
      low: takesTheTop(end ?? alone, { x: x(now), side: nowSide }),
    },
    grid: cuts(span, steps).map(x),
    ticks: ticks(span, steps).map((tick) => ({ x: x(tick.at), label: tick.label })),
    current: {
      geometry: {
        // A lone reading is not a curve: it stands where it was read — the
        // account's report — not at now, when nothing arrived.
        observed: lone ? [reading({ at: readAt, usedPct: window.usedPct })] : observed.map(reading),
        projected: !lone && newest !== undefined && paceEnds !== null ? [reading(newest), reading(paceEnds)] : null,
      },
      end,
      lone: alone,
    },
    usage: usedSteps(row),
    summary: `${window.agent} ${row.name}: ${formatPct(window.usedPct, "used")} used, ${formatStep(span.from, "hour", "long")} to ${formatStep(span.to, "hour", "long")}${lone ? `; ${LONE}` : ""}`,
  };
}

/** Whether the name at `point` has its place where now's name would be. */
function takesTheTop(point: (ChartPoint & { side: Side }) | null, now: { x: number; side: Side }): boolean {
  if (point === null || point.pct <= TOP_STRIP_PCT) return false;
  return Math.abs(point.x - now.x) < (point.side === now.side ? NAMES_MEET.sameSide : NAMES_MEET.between);
}

function usedSteps({ used }: LimitRow): LimitsChartView["usage"] {
  if (used === null || used.found.steps.every((step) => step.tokens === 0 && step.cacheReads === 0)) return [];
  const { from, to } = used.question;
  const x = (at: number) => clamp01((at - from) / (to - from));
  return used.found.steps.map((step) => {
    const reads = step.cacheReads > 0 ? ` · cache reads ${formatTokens(step.cacheReads)}` : "";
    return { x0: x(step.from), x1: x(step.to), note: `This machine that ${used.found.step}: ${formatTokens(step.tokens)} tokens${reads}` };
  });
}

/** Where the dashed line stops, named: the limit and when — in the warning's
 * colour — or the headroom left at the reset, in the verdict's own words. */
function forecastEnd({ forecast, paceEnds }: WindowStanding, x: (at: number) => number, now: number): LimitsChartView["current"]["end"] {
  if (paceEnds === null || (forecast.kind !== "out" && forecast.kind !== "lasts")) return null;
  const point = { x: x(paceEnds.at), pct: paceEnds.usedPct };
  const place = { side: point.x > 0.6 ? ("before" as const) : ("after" as const), below: point.pct > 80 };
  if (forecast.kind === "lasts") return { ...point, ...place, label: `~${formatPct(forecast.endPct, "left")} at reset` };
  const { text: label, className } = toned(`limit ~${formatMoment(forecast.outAt, now)}`, urgencyLevel(forecast.urgency));
  return { ...point, ...place, label, ...(className ? { className } : {}) };
}

/** The hover card at an inspected point of the chart: the instant with its
 * date — every instant on this chart is dated — whether it was reported or
 * projected and how full, and this machine's usage in the step under it,
 * while there is one (a projected day has none yet). */
export function limitsTooltipView(view: LimitsChartView, sample: BurnInspectionSample): BurnTooltipView {
  // Steps are half-open, but the reset is the last step's own end: a point
  // on the plot's right edge belongs to it.
  const step = view.usage.find((each) => sample.x >= each.x0 && (sample.x < each.x1 || each.x1 === 1)) ?? null;
  return burnTooltipView(sample, formatStep(Math.round(sample.at), "hour", "long"), step?.note ?? null);
}

/** The day (or hour) boundaries strictly inside the span. */
function cuts(span: Span, steps: UsageStepLength): number[] {
  const out: number[] = [];
  for (let at = nextStep(stepStart(span.from, steps), steps); at < span.to; at = nextStep(at, steps)) out.push(at);
  return out;
}

/** At most this many names under a chart; a longer window names every
 * second (third…) day instead of none. */
const MAX_TICKS = 10;

/** A label per day (or hour), at the middle of its stretch inside the span —
 * a sliver of a day (a window that starts at 17:00) carries none, and a long
 * window names every n-th one so the names fit. */
function ticks(span: Span, steps: UsageStepLength): { at: number; label: string }[] {
  const edges = [span.from, ...cuts(span, steps), span.to];
  const stretches = edges.slice(0, -1).map((from, index) => ({ from, to: edges[index + 1] ?? span.to }));
  // Half a day (half an hour) is room for a name; less is a sliver.
  const full = steps === "day" ? 12 * 60 * 60_000 : 30 * 60_000;
  const named = stretches.filter((stretch) => stretch.to - stretch.from >= full);
  const stride = Math.max(1, Math.ceil(named.length / MAX_TICKS));
  return named
    .filter((_, index) => index % stride === 0)
    .map((stretch) => ({ at: (stretch.from + stretch.to) / 2, label: formatStep(stepStart(stretch.from, steps), steps) }));
}
