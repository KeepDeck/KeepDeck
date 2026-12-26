import { useEffect, useMemo, useRef, useState } from "react";
import { useAgents } from "../../app/useAgents";
import { useLedgerStatus } from "../../app/useLedgerStatus";
import { useLimits } from "../../app/useLimits";
import type { StatsSessions, StatsView } from "../../app/useStatsView";
import { useUsageBackups } from "../../app/useUsageBackups";
import { useUsageFigures } from "../../app/useUsageFigures";
import { useWindowQuestions } from "../../app/useWindowQuestions";
import { useUsageRepair } from "../../app/useUsageRepair";
import type { StatsTab } from "../../domain/usage/statsTabs";
import { backupsView } from "../../presentation/stats/backupsView";
import { repairLink, repairNotice } from "../../presentation/stats/repairView";
import { backLink, daysThereAre, figuresPanelView, limitsPanelView, STATS_DIALOG, statsHeaderView, statsRange, type LensView } from "../../presentation/stats/statsDialogView";
import { pickedNow, statsScopeView } from "../../presentation/stats/statsScopeView";
import { statsTabStep } from "../../presentation/stats/statsTabs";
import { awardsOf, menuOf, tabQuestions } from "../../presentation/stats/usageQuestions";
import type { DeckWorkspace } from "../../presentation/stats/workspaceNames";
import { catalogSeriesColors } from "../../presentation/usagePalette";
import { CloseButton } from "../../ui/CloseButton";
import { ModalOverlay } from "../../ui/ModalOverlay";
import { useEscape, useHeldEnterGuard } from "../../ui/useEscape";
import { useWallClock } from "../../ui/useWallClock";
import { Achievements } from "./Achievements";
import { Breakdown } from "./Breakdown";
import { Overview } from "./Overview";
import { PeriodMenu } from "./PeriodMenu";
import { Providers } from "./Providers";
import { RepairNotice } from "./RepairNotice";
import { RepairPanel } from "./RepairPanel";
import { StatsPanel } from "./StatsPanel";
import { StatsScope } from "./StatsScope";
import { StreakBadge } from "./StreakBadge";
import { UsageBackups } from "./UsageBackups";
import { useDayVisit } from "./useDayVisit";
import { Weekly } from "./Weekly";

/** Global usage analytics has its own app surface: it is observational data,
 * not a setting, and it spans every workspace and CLI. The tab is CONTROLLED
 * by the app-layer owner (openStats/closeStats/selectStatsTab), so a deep
 * link can land on a tab whether or not the dialog is already open. */
export function StatsDialog({
  tab,
  onSelectTab,
  view,
  workspaces,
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
          <UsageStats tab={tab} onSelectTab={onSelectTab} view={view} workspaces={workspaces} sessions={sessions} />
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

/** Detailed local usage analytics: the header with its lenses, the tabs and
 * the selected one's panel. The period menu is global; the Limits tab
 * ignores it (subscription windows run on the provider's clock) and
 * achievements are all-time by definition. The figures are the core's
 * answers, kept up to date by the feed. What the shell shows is settled in
 * presentation/stats/statsDialogView.ts. */
export function UsageStats({
  tab,
  onSelectTab,
  view,
  workspaces,
  sessions,
}: {
  tab: StatsTab;
  onSelectTab(tab: StatsTab): void;
  view: StatsView;
  workspaces: readonly DeckWorkspace[];
  sessions: StatsSessions;
}) {
  const status = useLedgerStatus();
  const { agents } = useAgents();
  const { snapshot: repair, feed: repairFeed } = useUsageRepair();
  const backups = backupsView(useUsageBackups(status, repair.copy), status);
  /** The tab the double counts stand in the place of. A link from outside
   * leaves them as well, by the tab it changes. */
  const [repairingOn, setRepairingOn] = useState<StatsTab | null>(null);
  if (repairingOn !== null && repairingOn !== tab) setRepairingOn(null);
  const repairing = repairingOn === tab;
  const openRepair = () => setRepairingOn(tab);
  const focusTab = (id: StatsTab) => document.getElementById(`stats-tab-${id}`)?.focus();
  const closeRepair = () => {
    setRepairingOn(null);
    focusTab(tab);
  };
  // A day opened with a held Enter must not be left again by its repeats.
  useHeldEnterGuard();
  const periodRef = useRef<HTMLButtonElement | null>(null);
  const { backRef, landing, landed, openBar, openSquare, goBack } = useDayVisit(view, onSelectTab, periodRef);
  const select = (next: StatsTab) => {
    landed();
    setRepairingOn(null);
    onSelectTab(next);
  };
  const pastRepairs = repairLink(repair.repairs);
  // One map for every tab, so the chart, the weeks and the provider cards
  // can never disagree on a hue.
  const colors = useMemo(() => catalogSeriesColors(agents), [agents]);
  // Each agent's mark, so a provider is named the way the deck names it.
  const agentIcons = useMemo(() => new Map(agents.map((agent) => [agent.id, agent.icon ?? null])), [agents]);
  const limits = useLimits();
  const { period, measure, dimension, opened, week, workspace: picked, selectWorkspace } = view;
  const workspace = picked?.identity ?? null;
  const questions = useMemo(
    () => tabQuestions(tab, { period, workspace, measure, dimension, opened, week }),
    [tab, period, workspace, measure, dimension, opened, week],
  );
  const windows = useWindowQuestions(tab === "limits" ? limits : null);
  const figures = useUsageFigures(tab, tab === "limits" ? windows : questions);
  const menu = menuOf(figures.reply);
  const awards = awardsOf(figures.reply)?.found.awards ?? null;
  // Kept with the pick, for the tabs that ask for no menu.
  const known = pickedNow(menu, picked);
  useEffect(() => {
    if (known !== picked) selectWorkspace(known);
  }, [known, picked, selectWorkspace]);
  const scope = useMemo(() => statsScopeView(menu, { tab, repairing, picked, deck: workspaces }), [menu, tab, repairing, picked, workspaces]);
  const now = useWallClock(figures.reply?.now);
  const days = daysThereAre(figures.reply, now);
  const header = statsHeaderView(tab, period, measure, days.last, repairing);
  const range = statsRange(tab, figures.reply, days.last, repairing);
  const back = backLink(view.visit, tab, days.last, repairing);

  return (
    <div className="stats">
      <div className="stats__head">
        <p className="stats__range">
          {back !== null && (
            <button ref={backRef} type="button" className="stats__link stats__back" onClick={(event) => goBack(event.detail === 0)}>
              {back}
            </button>
          )}
          {range}
        </p>
        <div className="stats__filters">
          <Lens lens={header.measure} onPick={view.selectMeasure} />
          <StatsScope scope={scope} onPick={selectWorkspace} />
          <PeriodMenu menu={header.period} period={period} days={days} onPick={view.selectPeriod} buttonRef={periodRef} />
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
            select(next);
            focusTab(next);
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
              onClick={() => select(candidate.id)}
            >
              {candidate.label}
            </button>
          ))}
        </div>
      </div>
      {repairing ? (
        <RepairPanel snapshot={repair} feed={repairFeed} backups={backups !== null} onClose={closeRepair} />
      ) : tab === "limits" ? (
        <StatsPanel tab={tab} view={limitsPanelView(status, backups !== null)}>
          <Providers limits={limits} reply={figures.reply} colors={colors} agentIcons={agentIcons} />
        </StatsPanel>
      ) : (
        <StatsPanel tab={tab} view={figuresPanelView(tab, figures, status, backups !== null)}>
          {figures.reply && tab === "breakdown" && (
            <Breakdown reply={figures.reply} view={view} deck={workspaces} agents={agents} colors={colors} sessions={sessions} />
          )}
          {figures.reply && tab === "weekly" && (
            <Weekly
              reply={figures.reply}
              deck={workspaces}
              onSelectWeek={view.selectWeek}
              onOpenGallery={() => onSelectTab("achievements")}
              onOpenDay={openSquare}
              landing={landing}
              onLanded={landed}
            />
          )}
          {awards && tab === "achievements" && <Achievements awards={awards} />}
          {figures.reply && tab === "overview" && (
            <>
              <RepairNotice text={repairNotice(repair.repairs)} onOpen={openRepair} />
              <Overview
                reply={figures.reply}
                deck={workspaces}
                colors={colors}
                agentIcons={agentIcons}
                limits={limits}
                onOpenLimits={() => onSelectTab("limits")}
                onOpenBreakdown={(dimension) => {
                  view.selectDimension(dimension);
                  onSelectTab("breakdown");
                }}
                onOpenDay={openBar}
              />
            </>
          )}
        </StatsPanel>
      )}
      {backups && <UsageBackups view={backups} />}
      {pastRepairs !== null && !repairing && (
        <button type="button" className="stats__link stats__repairs" onClick={openRepair}>
          {pastRepairs}
        </button>
      )}
    </div>
  );
}

/** The header's lens on what the numbers count: a row of pressed choices that
 * idles, disabled rather than hidden, on a tab that never reads it, so the
 * header never jumps. */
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
