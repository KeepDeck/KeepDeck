import { lazy, Suspense, useMemo } from "react";
import type { AgentIcon } from "../../domain/agents/agents";
import type { LimitsStanding } from "../../ipc/generated/limits/LimitsStanding";
import type { UsageGrouping } from "../../ipc/generated/usage/UsageGrouping";
import type { UsageReply } from "../../ipc/generated/usage/UsageReply";
import { CHART_HEIGHT } from "../../presentation/stats/chartPalette";
import { limitsNowView, type LimitsGlanceView } from "../../presentation/stats/limitsGlanceView";
import { overviewView, type CellView, type HeadlineView, type TopListView } from "../../presentation/stats/overviewView";
import { usageChartView } from "../../presentation/stats/usageChartView";
import { timelineOf } from "../../presentation/stats/usageQuestions";
import type { DeckWorkspace } from "../../presentation/stats/workspaceNames";
import { ErrorBoundary } from "../../ui/ErrorBoundary";
import { AgentGlyph } from "../../ui/AgentGlyph";
import { UsageWindowBar } from "../usage/UsageWindowBar";
import { loadUsageChart } from "./usageChartChunk";

/** The chart comes with its code, fetched apart (usageChartChunk.ts). */
const UsageChart = lazy(loadUsageChart);

/** The Overview tab body: the band of figures, the usage over the period in
 * the reader's measure, where and on what it went, and a glance at the
 * limits. What it says is settled in presentation/stats/overviewView.ts,
 * usageChartView.ts and limitsGlanceView.ts; mounted only while its tab is
 * selected, so its views are memoized here. */
export function Overview({
  reply,
  deck,
  colors,
  agentIcons,
  limits,
  onOpenLimits,
  onOpenBreakdown,
  onOpenDay,
}: {
  /** What the core answered last. */
  reply: UsageReply;
  /** The deck's workspaces, for their names now. */
  deck: readonly DeckWorkspace[];
  /** The dialog's series colours (presentation/usagePalette.ts). */
  colors: ReadonlyMap<string, string>;
  /** Each agent's mark, by agent id — a provider is named by its icon. */
  agentIcons: ReadonlyMap<string, AgentIcon | null>;
  /** How the providers' limits stand, account-wide whatever is picked; null
   * while that is not known. */
  limits: LimitsStanding | null;
  onOpenLimits(): void;
  onOpenBreakdown(dimension: UsageGrouping): void;
  /** A press on a day's bar, by its date; the same function every time, or
   * the chart is drawn again. */
  onOpenDay(date: string, withKey: boolean): void;
}) {
  const view = useMemo(() => overviewView(reply, { deck, colors }), [reply, deck, colors]);
  // Keyed on the timeline alone: an answer that changes no bar keeps it, and
  // the chart is not drawn again.
  const timeline = timelineOf(reply);
  const since = reply.ledgerSince;
  const chart = useMemo(() => timeline && usageChartView(timeline, colors, since), [timeline, colors, since]);
  const limitsView = useMemo(() => limitsNowView(limits), [limits]);
  if (view === null || chart === null) return null;
  return (
    <>
      <section className="stats__band" aria-label={view.label}>
        <Figure figure={view.headline} headline={view.headline} />
        {view.parts.map((part) => (
          <Figure key={part.label} figure={part} />
        ))}
      </section>
      <section className="stats__section stats__chart" aria-label={chart.title}>
        <header className="stats__chart-head">
          <h3>{chart.title}</h3>
          <span className="stats__legend">
            {view.legend.map((entry) => (
              <span key={entry.agent}>
                <i style={{ background: entry.color }} />
                {entry.agent}
                <b>{entry.amount}</b>
              </span>
            ))}
          </span>
        </header>
        {view.chartNote !== null ? (
          // The card keeps the chart's height: the page does not jump.
          <p className="stats__chart-empty" style={{ height: CHART_HEIGHT }}>
            {view.chartNote}
          </p>
        ) : (
          // A failed chunk load loses the chart, never the app — without a
          // boundary a rejected lazy import unwinds to the root and blanks
          // the whole window.
          <ErrorBoundary label="Statistics chart" fallback={<p className="stats__warning">{view.chartError}</p>}>
            <Suspense fallback={<div style={{ height: CHART_HEIGHT }} aria-hidden />}>
              <UsageChart view={chart} onOpenDay={onOpenDay} />
            </Suspense>
          </ErrorBoundary>
        )}
      </section>
      <div className="stats__lists">
        {view.lists.map((list) => (
          <TopList key={list.title} list={list} onOpen={() => onOpenBreakdown(list.dimension)} />
        ))}
        <LimitsGlance view={limitsView} icons={agentIcons} onOpen={onOpenLimits} />
      </div>
    </>
  );
}

function Figure({ figure, headline = null }: { figure: CellView; headline?: HeadlineView | null }) {
  const change = headline?.change;
  return (
    <div className={`stats__figure${headline ? " stats__figure--hero" : ""}`}>
      <span className="stats__figure-label">{figure.label}</span>
      <span className="stats__figure-amount" title={headline?.compared ?? undefined}>
        <b className="stats__figure-value">{figure.value}</b>
        {change && <span className={`stats__change stats__change--${change.tone}`}>{change.text}</span>}
      </span>
      {figure.caption !== null && <span className="stats__figure-caption">{figure.caption}</span>}
    </div>
  );
}

function TopList({ list, onOpen }: { list: TopListView; onOpen(): void }) {
  return (
    <section className="stats__top" aria-label={list.title}>
      <h3>
        {list.title}
        <button type="button" className="stats__link" onClick={onOpen}>
          {list.link}
        </button>
      </h3>
      {list.empty !== null && <p className="stats__top-empty">{list.empty}</p>}
      {list.rows.map((row) => (
        <div key={row.key} className={`stats__top-row${row.folded ? " stats__top-row--folded" : ""}`}>
          <span className="stats__top-name" title={row.title}>
            {row.name}
            {row.source !== null && <small>{row.source}</small>}
          </span>
          <b>{row.amount}</b>
        </div>
      ))}
    </section>
  );
}

function LimitsGlance({
  view,
  icons,
  onOpen,
}: {
  view: LimitsGlanceView;
  icons: ReadonlyMap<string, AgentIcon | null>;
  onOpen(): void;
}) {
  return (
    <section className="stats__top" aria-label={view.title}>
      <h3>
        {view.title}
        <button type="button" className="stats__link" onClick={onOpen}>
          {view.link}
        </button>
      </h3>
      {view.empty !== null && <p className="stats__top-empty">{view.empty}</p>}
      {view.providers.map((provider) => (
        <div key={provider.agent} className="stats__glance-provider">
          {provider.windows.map((window) => (
            <div key={window.id}>
              <div className={`stats__glance-window${window.window.over ? " stats__glance-window--expired" : ""}`}>
                <span className="stats__glance-agent">
                  {window.agent !== null && (
                    <>
                      <AgentGlyph icon={icons.get(provider.agent) ?? null} />
                      <span className="stats__glance-name" title={window.agent}>
                        {window.agent}
                      </span>
                      {provider.age && <small className={`stats__glance-age ${provider.age.className ?? ""}`}>{provider.age.text}</small>}
                    </>
                  )}
                </span>
                <span className="stats__glance-label">{window.label}</span>
                <UsageWindowBar window={window.window} />
                <span className={`stats__glance-pct ${window.percent.className ?? ""}`}>{window.percent.text}</span>
                <span className="stats__glance-reset">{window.reset}</span>
              </div>
              {window.alarm && <small className={`stats__glance-note ${window.alarm.className ?? ""}`}>{window.alarm.text}</small>}
            </div>
          ))}
        </div>
      ))}
    </section>
  );
}
