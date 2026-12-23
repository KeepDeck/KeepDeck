import { useState, type KeyboardEvent } from "react";
import { BY_KEY } from "@keepdeck/ui-kit/focusShown";
import { Bar, BarChart, BarStack, DefaultZIndexes, ResponsiveContainer, Tooltip, usePlotArea, XAxis, YAxis, ZIndexLayer } from "recharts";
import {
  CHART_BAR_RADIUS,
  CHART_CURSOR_FILL,
  CHART_HEIGHT,
  CHART_TEXT_SIZE,
  CHART_TICK_INK,
} from "../../presentation/stats/chartPalette";
import { cursorStop, inChord } from "../../presentation/stats/cursorStep";
import {
  barStep,
  stepValue,
  usageTipView,
  type ChartStep,
  type UsageChartView,
  type UsageTipView,
} from "../../presentation/stats/usageChartView";

/**
 * Usage over time in the reader's measure, stacked by agent — wide flush columns with the stack's
 * cap rounded, a quiet value axis, the exact figures in the hover card.
 * Colours come from the roster-stable series palette; what the chart and
 * its card say is settled in presentation/stats/usageChartView.ts. Series
 * read through accessor functions, so an agent id can never collide with
 * an axis field or be misread as a lodash property path. A day's bar opens
 * the day.
 */
export function UsageChart({ view, onOpenDay }: { view: UsageChartView; onOpenDay(date: string, withKey: boolean): void }) {
  const opens = view.steps.some(({ door }) => door !== null);
  return (
    <ResponsiveContainer width="100%" height={CHART_HEIGHT}>
      <BarChart
        data={view.steps}
        margin={{ top: 4, right: 0, left: 0, bottom: 0 }}
        barCategoryGap="14%"
        // Bars that open are the keyboard's stops themselves.
        accessibilityLayer={!opens}
      >
        <XAxis
          dataKey="key"
          tickFormatter={view.tick}
          tick={{ fill: CHART_TICK_INK, fontSize: CHART_TEXT_SIZE }}
          axisLine={false}
          tickLine={false}
          minTickGap={24}
        />
        <YAxis
          tickFormatter={view.axis}
          tick={{ fill: CHART_TICK_INK, fontSize: CHART_TEXT_SIZE }}
          axisLine={false}
          tickLine={false}
          width={52}
          tickCount={4}
        />
        <Tooltip
          cursor={{ fill: CHART_CURSOR_FILL }}
          isAnimationActive={false}
          wrapperStyle={{ zIndex: 1 }}
          // The hovered step is found by its key, the x value recharts
          // reports — its own payload row is untyped.
          content={(props) => <StepTip tip={usageTipView(view, props.active === true, props.label)} />}
        />
        {/* The stack is rounded as ONE column — its cap's corners, whatever
            segment is on top. */}
        <BarStack radius={[CHART_BAR_RADIUS, CHART_BAR_RADIUS, 0, 0]}>
          {view.agents.map((agent) => (
            <Bar
              key={agent}
              name={agent}
              dataKey={(step: ChartStep) => stepValue(step, agent)}
              fill={view.color(agent)}
              isAnimationActive={false}
            />
          ))}
        </BarStack>
        {opens && <DayDoors steps={view.steps} onOpen={onOpenDay} />}
      </BarChart>
    </ResponsiveContainer>
  );
}

/** The days as buttons, each as wide as its bar's place and as high as the
 * chart, over the bars. The keyboard has one stop among them, on the last
 * one first. */
function DayDoors({ steps, onOpen }: { steps: readonly ChartStep[]; onOpen(date: string, withKey: boolean): void }) {
  const plot = usePlotArea();
  const [stop, setStop] = useState<string | null>(null);
  if (!plot) return null;
  const width = plot.width / steps.length;
  const doors = steps.flatMap(({ key, step, door }, at) => (door === null ? [] : [{ key, date: step.day, label: door, x: plot.x + at * width }]));
  const stopAt = cursorStop(doors.map(({ key }) => key), stop);
  const onKeyDown = (event: KeyboardEvent<SVGElement>, at: number, date: string) => {
    if (inChord(event)) return;
    if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      if (!event.repeat) onOpen(date, true);
      return;
    }
    const to = barStep(event.key, at, doors.length);
    if (to === null) return;
    event.preventDefault();
    const next = event.currentTarget.parentElement?.children[to];
    if (next instanceof SVGElement) next.focus(BY_KEY);
  };
  return (
    <ZIndexLayer zIndex={DefaultZIndexes.activeBar}>
      <g>
        {doors.map(({ key, date, label, x }, at) => (
          <rect
            key={key}
            className="stats__bar-door"
            x={x}
            y={plot.y}
            width={width}
            height={plot.height}
            role="button"
            tabIndex={at === stopAt ? 0 : -1}
            aria-label={label}
            onClick={() => onOpen(date, false)}
            onKeyDown={(event) => onKeyDown(event, at, date)}
            onFocus={(event) => {
              setStop(key);
              pointAt(event.currentTarget);
            }}
            onBlur={(event) => event.currentTarget.dispatchEvent(new MouseEvent("mouseout", { bubbles: true }))}
          />
        ))}
      </g>
    </ZIndexLayer>
  );
}

/** Shows the hover card of a bar the keyboard is on. The chart's library
 * opens it by the pointer alone once its own keyboard is off. */
function pointAt(bar: SVGElement) {
  const { left, top, width, height } = bar.getBoundingClientRect();
  bar.dispatchEvent(new MouseEvent("mousemove", { bubbles: true, clientX: left + width / 2, clientY: top + height / 2 }));
}

function StepTip({ tip }: { tip: UsageTipView | null }) {
  if (!tip) return null;
  return (
    <div className="stats__chart-tip">
      <b>{tip.heading}</b>
      {tip.rows.map((row) => (
        <span className="stats__chart-tip-row" key={row.agent}>
          <span className="stats__chart-tip-name">
            <i style={{ background: row.color }} />
            {row.agent}
          </span>
          <span className="stats__chart-tip-total">{row.amount}</span>
        </span>
      ))}
      {tip.cacheReads !== null && (
        <span className="stats__chart-tip-row stats__chart-tip-row--apart">
          <span className="stats__chart-tip-name">{tip.cacheReads.label}</span>
          <span className="stats__chart-tip-total">{tip.cacheReads.amount}</span>
        </span>
      )}
      {tip.unpriced !== null && <small className="stats__chart-tip-note">{tip.unpriced}</small>}
    </div>
  );
}
