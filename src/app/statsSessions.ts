import { sessionClaimant, type Pane, type SessionClaimKey } from "../domain/deck";
import type { StatsSessions } from "./useStatsView";

/**
 * Statistics' door to the pane a session runs in. Whether a pane holds the
 * session is the claimant every resume surface agrees through; bringing it
 * in front closes the dialog FIRST — it would cover the pane — and then
 * shows the pane the way every other path of the person's does. A session no pane
 * holds any longer (it closed while the row was on screen) opens nothing.
 */
export function createStatsSessions(deps: {
  storeId?(agent: string): string;
  workspaces(): readonly { id: string; panes: Pane[] }[];
  blocked(paneId: string): boolean;
  closeStats(): void;
  showPane(wsId: string, paneId: string): void;
}): StatsSessions {
  const claimantOf = (session: SessionClaimKey) => sessionClaimant(deps.workspaces(), session, deps.blocked, deps.storeId);
  return {
    held: (session) => claimantOf(session) !== null,
    reveal: (session) => {
      const claimant = claimantOf(session);
      if (claimant === null) return;
      deps.closeStats();
      deps.showPane(claimant.wsId, claimant.pane.id);
    },
  };
}
