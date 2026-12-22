import { useEffect, useMemo, type ReactElement } from "react";
import { useLimits } from "../../app/useLimits";
import { useUsageHistorySnapshot } from "../../app/useUsageHistorySnapshot";
import { useAgents } from "../../app/useAgents";
import { usageSeriesColors } from "../../presentation/usagePalette";
import { useUsageBackups } from "../../app/useUsageBackups";
import { useUsageFigures } from "../../app/useUsageFigures";
import type { StatsSessions, StatsView } from "../../app/useStatsView";
import type { TeamHistory } from "../../domain/usage/stats/teams";
import { latestOccurredAt } from "../../domain/usage/history/ledger";
import { backupsView } from "../../presentation/stats/backupsView";
import { pickedNow, statsScopeView } from "../../presentation/stats/statsScopeView";
import type { StatsTab } from "../../domain/usage/statsTabs";
import { STATS_DIALOG, statsHeaderView, statsPanelView, type LensView } from "../../presentation/stats/statsDialogView";
import { statsTabStep } from "../../presentation/stats/statsTabs";
import { menuOf, tabQuestions } from "../../presentation/stats/usageQuestions";
import type { DeckWorkspace } from "../../presentation/stats/workspaceNames";
import { CloseButton } from "../../ui/CloseButton";
import { ModalOverlay } from "../../ui/ModalOverlay";
import { useEscape } from "../../ui/useEscape";
import { useWallClock } from "../../ui/useWallClock";
import { Achievements } from "./Achievements";
import { Breakdown } from "./Breakdown";
import { Weekly } from "./Weekly";
import { Overview } from "./Overview";
import { Providers } from "./Providers";
import { StatsScope } from "./StatsScope";
import { StreakBadge } from "./StreakBadge";
import { UsageBackups } from "./UsageBackups";

/** Global usage analytics has its own app surface: it is observational data,
 * not a setting, and it spans every workspace and CLI. The tab is CONTROLLED
 * by the app-layer owner (openStats/closeStats/selectStatsTab), so a deep
 * link can land on a tab whether or not the dialog is already open. */
export function StatsDialog({
  tab,
  onSelectTab,
  view,
  workspaces,
  teams,
  sessions,
  onClose,
  canClose = true,
}: {
  tab: StatsTab;
  onSelectTab(tab: StatsTab): void;
  /** What the reader set the statistics to — held by the app-layer owner,
   * so it outlives the dialog. */
  view: StatsView;
  /** The deck's workspaces, whose names a workspace of the history that is
   * still there goes by. */
  workspaces: readonly DeckWorkspace[];
  /** What the session journal says of past sessions' teams. */
  teams: TeamHistory;
  /** Whether a pane holds a session, and bringing it in front. */
  sessions: StatsSessions;
  onClose(): void;
  /** False while a transaction is stacked over this dialog: `onClose` refuses
   * then, so Escape must not be claimed either. */
  canClose?: boolean;
}) {
  useEscape(onClose, canClose);
  return (
    <ModalOverlay>
      <div
        className="form stats-dialog"
        role="dialog"
        aria-modal="true"
        aria-label={STATS_DIALOG.title}
      >
        <div className="stats-dialog__head">
          <h2 className="form__title stats-dialog__title">{STATS_DIALOG.title}</h2>
          <CloseButton label={STATS_DIALOG.close} onClick={onClose} />
        </div>
        <div className="stats-dialog__body">
          <UsageStats tab={tab} onSelectTab={onSelectTab} view={view} workspaces={workspaces} teams={teams} sessions={sessions} />
        </div>
        <div className="confirm__actions stats-dialog__actions">
          <StreakBadge />
          <button type="button" className="form__create" onClick={onClose} autoFocus>
            {STATS_DIALOG.done}
          </button>
        </div>
      </div>
    </ModalOverlay>
  );
}

/** Detailed local usage analytics. Account-limit windows deliberately remain
 * in the top-bar popover; this view consumes the durable pane ledger plus
 * the live account snapshot for the Limits tab. The period switcher is
 * global; the Limits tab ignores it (subscription windows run on the
 * provider's clock) and achievements are all-time by definition. Period
 * aggregates are memoized on their inputs — a ledger append recomputes them
 * once, not once per render. What the shell shows is settled in
 * presentation/stats/statsDialogView.ts. */
export function UsageStats({
  tab,
  onSelectTab,
  view,
  workspaces,
  teams,
  sessions,
}: {
  tab: StatsTab;
  onSelectTab(tab: StatsTab): void;
  view: StatsView;
  workspaces: readonly DeckWorkspace[];
  teams: TeamHistory;
  sessions: StatsSessions;
}) {
  const history = useUsageHistorySnapshot();
  // One map for every tab, so the chart, the weeks and the provider cards
  // can never disagree on a hue.
  const { agents } = useAgents();
  const { ledger } = history;
  const backups = backupsView(useUsageBackups(history.status));
  const backupsListed = backups !== null;
  const seriesColors = useMemo(() => usageSeriesColors(ledger.events, agents), [ledger, agents]);
  // Each agent's mark, so a provider is named the way the deck names it.
  const agentIcons = useMemo(() => new Map(agents.map((agent) => [agent.id, agent.icon ?? null])), [agents]);
  const limits = useLimits();
  const { period } = view;
  // THE tab body's one clock: stable between 30s ticks, so it sits in every
  // memo's deps — aggregates, captions and bars all agree on the same now,
  // and a reset passing while the dialog idles demotes the whole card. The
  // ledger's newest instant floors it, so an append seconds after a tick is
  // inside the queries' `<= now` bound immediately.
  const latest = useMemo(
    () => latestOccurredAt(ledger.events),
    [ledger],
  );
  const now = useWallClock(latest);
  const header = statsHeaderView(tab, period, now, view.measure);
  const { measure, workspace: picked, selectWorkspace } = view;
  const workspace = picked?.identity ?? null;
  const questions = useMemo(() => tabQuestions(tab, { period, workspace, measure }), [tab, period, workspace, measure]);
  const { reply } = useUsageFigures(questions);
  const menu = menuOf(reply);
  // Kept with the pick, for the tabs that ask for no menu.
  const known = pickedNow(menu, picked);
  useEffect(() => {
    if (known !== picked) selectWorkspace(known);
  }, [known, picked, selectWorkspace]);
  const scope = useMemo(() => statsScopeView(menu, { tab, picked, deck: workspaces }), [menu, tab, picked, workspaces]);
  const panel = useMemo(
    () =>
      statsPanelView(
        tab,
        { ready: history.ready, status: history.status, rows: ledger.events },
        { period, now, workspace, backups: backupsListed },
      ),
    [tab, history.ready, history.status, ledger, period, now, workspace, backupsListed],
  );

  /** The tab body. The switch is exhaustive — a new tab id fails to compile
   * here until it brings a body. */
  const tabBody = (current: StatsTab): ReactElement => {
    switch (current) {
      case "overview":
        return (
          <Overview
            ledger={ledger}
            period={period}
            workspace={workspace}
            measure={view.measure}
            now={now}
            colors={seriesColors}
            agentIcons={agentIcons}
            limits={limits}
            onOpenLimits={() => onSelectTab("limits")}
            onOpenBreakdown={(dimension) => {
              view.selectDimension(dimension);
              onSelectTab("breakdown");
            }}
          />
        );
      case "breakdown":
        return (
          <Breakdown
            ledger={ledger}
            period={period}
            workspace={workspace}
            now={now}
            colors={seriesColors}
            perModelSince={history.perModelSince}
            teams={teams}
            sessions={sessions}
            dimension={view.dimension}
            order={view.order}
            measure={view.measure}
            onSelectDimension={view.selectDimension}
            onSelectOrder={view.selectOrder}
          />
        );
      case "limits":
        return (
          <Providers
            limits={limits}
            ledger={ledger}
            colors={seriesColors}
            agentIcons={agentIcons}
          />
        );
      case "weekly":
        return (
          <Weekly
            ledger={ledger}
            now={now}
            week={view.week}
            onSelectWeek={view.selectWeek}
            teams={teams}
            measure={view.measure}
            onOpenGallery={() => onSelectTab("achievements")}
          />
        );
      case "achievements":
        return <Achievements ledger={ledger} />;
    }
  };

  return (
    <div className="stats">
      <div className="stats__head">
        <p className="stats__range">{header.range}</p>
        <div className="stats__filters">
          <Lens lens={header.measure} onPick={view.selectMeasure} />
          <StatsScope scope={scope} onPick={selectWorkspace} />
          <Lens lens={header.period} onPick={view.selectPeriod} />
        </div>
      </div>
      {/* The ARIA tabs pattern in full: roving tabIndex (one tab stop for
          the strip, arrows move within it) and an explicit tab↔panel
          association — without these a screen reader hears "tab, selected"
          with no panel to land on. */}
      <div className="stats__tabrow">
        <div
          className="stats__tabs"
          role="tablist"
          aria-label={STATS_DIALOG.tabList}
          onKeyDown={(keyEvent) => {
            const next = statsTabStep(tab, keyEvent.key);
            if (next === null) return;
            keyEvent.preventDefault();
            onSelectTab(next);
            document.getElementById(`stats-tab-${next}`)?.focus();
          }}
        >
          {header.tabs.map((candidate) => (
            <button
              key={candidate.id}
              id={`stats-tab-${candidate.id}`}
              type="button"
              role="tab"
              aria-selected={candidate.active}
              aria-controls="stats-tabpanel"
              tabIndex={candidate.active ? 0 : -1}
              className={`stats__tab${candidate.active ? " stats__tab--active" : ""}`}
              onClick={() => onSelectTab(candidate.id)}
            >
              {candidate.label}
            </button>
          ))}
        </div>
      </div>
      <div
        id="stats-tabpanel"
        role="tabpanel"
        aria-labelledby={`stats-tab-${tab}`}
        className={`stats__tabpanel${panel.kind === "tab" && panel.fills ? " stats__tabpanel--fill" : ""}`}
      >
        {panel.kind === "loading" ? (
          <p className="stats__empty">{panel.text}</p>
        ) : panel.kind === "unavailable" ? (
          <p className="stats__empty kd-selectable" role="alert">
            {panel.text}
          </p>
        ) : (
          <>
            {panel.warning !== null && <p className="stats__warning kd-selectable">{panel.warning}</p>}
            {panel.kind === "empty" ? (
              <p className="stats__empty">{panel.text}</p>
            ) : (
              tabBody(panel.tab)
            )}
          </>
        )}
      </div>
      {backups && <UsageBackups view={backups} />}
    </div>
  );
}

/** One of the header's lenses — what the numbers count, or over which days:
 * a row of pressed choices that idles, disabled rather than hidden, on a
 * tab that never reads it, so the header never jumps. */
function Lens<T>({ lens, onPick }: { lens: LensView<T>; onPick(value: T): void }) {
  return (
    <div
      className={`stats__lens${lens.idle ? " stats__lens--idle" : ""}`}
      // role=group makes the label perceivable — on a bare div (implicit
      // role generic) aria-label is ignored by assistive tech.
      role="group"
      aria-label={lens.label}
      aria-disabled={lens.idle}
    >
      {lens.choices.map((choice) => (
        <button
          key={choice.key}
          type="button"
          className={choice.active ? "stats__lens--active" : ""}
          aria-pressed={choice.active}
          disabled={lens.idle}
          onClick={() => onPick(choice.value)}
        >
          {choice.label}
        </button>
      ))}
    </div>
  );
}
