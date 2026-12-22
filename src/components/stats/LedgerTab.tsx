import { useMemo, type ReactElement } from "react";
import { useUsageHistorySnapshot } from "../../app/useUsageHistorySnapshot";
import type { AgentIcon } from "../../domain/agents/agents";
import type { StatsTab } from "../../domain/usage/statsTabs";
import type { LimitsStanding } from "../../ipc/generated/limits/LimitsStanding";
import type { UsageReply } from "../../ipc/generated/usage/UsageReply";
import { statsPanelView } from "../../presentation/stats/statsDialogView";
import type { FiguresTab } from "../../presentation/stats/usageQuestions";
import { Achievements } from "./Achievements";
import { Providers } from "./Providers";
import { StatsPanel } from "./StatsPanel";

/** A tab that still reads the ledger's rows. They are here, so that a tab the
 * core's answers fill does not follow them. Limits takes no more of them than
 * whether there are any, for what stands above it. */
export function LedgerTab({
  tab,
  colors,
  agentIcons,
  limits,
  reply,
  backups,
}: {
  tab: Exclude<StatsTab, FiguresTab>;
  /** The dialog's series colours (presentation/usagePalette.ts). */
  colors: ReadonlyMap<string, string>;
  agentIcons: ReadonlyMap<string, AgentIcon | null>;
  limits: LimitsStanding | null;
  /** What the core answered the tab that asks something. */
  reply: UsageReply | null;
  /** Whether copies of the history are listed in the dialog. */
  backups: boolean;
}) {
  const { ledger, ready, status } = useUsageHistorySnapshot();
  const panel = useMemo(
    () => statsPanelView(tab, { ready, status, rows: ledger.events }, backups),
    [tab, ready, status, ledger, backups],
  );

  /** The switch is exhaustive — a new tab id fails to compile here until it
   * brings a body. */
  const body = (): ReactElement => {
    switch (tab) {
      case "limits":
        return <Providers limits={limits} reply={reply} colors={colors} agentIcons={agentIcons} />;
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
