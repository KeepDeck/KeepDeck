import { useMemo } from "react";
import { useUsageHistorySnapshot } from "../../app/useUsageHistorySnapshot";
import { statsPanelView } from "../../presentation/stats/statsDialogView";
import { Achievements } from "./Achievements";
import { StatsPanel } from "./StatsPanel";

/** The badges, which are counted over the ledger's rows. They are read here,
 * so that a tab the core's answers fill does not follow them. */
export function LedgerTab({
  tab,
  backups,
}: {
  /** No other one reads rows. */
  tab: "achievements";
  /** Whether copies of the history are listed in the dialog. */
  backups: boolean;
}) {
  const { ledger, ready, status } = useUsageHistorySnapshot();
  const panel = useMemo(
    () => statsPanelView(tab, { ready, status, rows: ledger.events }, backups),
    [tab, ready, status, ledger, backups],
  );
  return (
    <StatsPanel tab={tab} view={panel}>
      <Achievements ledger={ledger} />
    </StatsPanel>
  );
}
