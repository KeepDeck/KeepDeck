import { useMemo, type ReactElement } from "react";
import type { StatsSessions, StatsView } from "../../app/useStatsView";
import { useUsageHistorySnapshot } from "../../app/useUsageHistorySnapshot";
import type { AgentIcon } from "../../domain/agents/agents";
import { latestOccurredAt } from "../../domain/usage/history/ledger";
import type { TeamHistory } from "../../domain/usage/stats/teams";
import type { StatsTab } from "../../domain/usage/statsTabs";
import type { LimitsStanding } from "../../ipc/generated/limits/LimitsStanding";
import { statsPanelView } from "../../presentation/stats/statsDialogView";
import { useWallClock } from "../../ui/useWallClock";
import { Achievements } from "./Achievements";
import { Breakdown } from "./Breakdown";
import { Providers } from "./Providers";
import { StatsPanel } from "./StatsPanel";
import { Weekly } from "./Weekly";

/** A tab that still reads the ledger's rows. The rows and the clock they are
 * cut by are here, so that a tab the core's answers fill follows neither. */
export function LedgerTab({
  tab,
  onSelectTab,
  view,
  teams,
  sessions,
  colors,
  agentIcons,
  limits,
  backups,
}: {
  tab: Exclude<StatsTab, "overview">;
  onSelectTab(tab: StatsTab): void;
  view: StatsView;
  teams: TeamHistory;
  sessions: StatsSessions;
  /** The dialog's series colours (presentation/usagePalette.ts). */
  colors: ReadonlyMap<string, string>;
  agentIcons: ReadonlyMap<string, AgentIcon | null>;
  limits: LimitsStanding | null;
  /** Whether copies of the history are listed in the dialog. */
  backups: boolean;
}) {
  const { ledger, ready, status, perModelSince } = useUsageHistorySnapshot();
  const { period, measure } = view;
  const workspace = view.workspace?.identity ?? null;
  // THE tab body's one clock: stable between 30s ticks, so it sits in every
  // memo's deps — aggregates, captions and bars all agree on the same now.
  // The ledger's newest instant floors it, so an append seconds after a tick
  // is inside the queries' `<= now` bound immediately.
  const latest = useMemo(() => latestOccurredAt(ledger.events), [ledger]);
  const now = useWallClock(latest);
  const panel = useMemo(
    () => statsPanelView(tab, { ready, status, rows: ledger.events }, { period, now, workspace, backups }),
    [tab, ready, status, ledger, period, now, workspace, backups],
  );

  /** The switch is exhaustive — a new tab id fails to compile here until it
   * brings a body. */
  const body = (): ReactElement => {
    switch (tab) {
      case "breakdown":
        return (
          <Breakdown
            ledger={ledger}
            period={period}
            workspace={workspace}
            now={now}
            colors={colors}
            perModelSince={perModelSince}
            teams={teams}
            sessions={sessions}
            dimension={view.dimension}
            order={view.order}
            measure={measure}
            onSelectDimension={view.selectDimension}
            onSelectOrder={view.selectOrder}
          />
        );
      case "limits":
        return <Providers limits={limits} ledger={ledger} colors={colors} agentIcons={agentIcons} />;
      case "weekly":
        return (
          <Weekly
            ledger={ledger}
            now={now}
            week={view.week}
            onSelectWeek={view.selectWeek}
            teams={teams}
            measure={measure}
            onOpenGallery={() => onSelectTab("achievements")}
          />
        );
      case "achievements":
        return <Achievements ledger={ledger} />;
    }
  };
  return (
    <StatsPanel tab={tab} view={panel}>
      {body()}
    </StatsPanel>
  );
}
