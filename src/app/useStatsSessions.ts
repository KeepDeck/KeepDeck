import { useCallback, useRef } from "react";
import { sessionClaimant, type Pane, type SessionClaimKey } from "../domain/deck";
import type { StatsSessions } from "./useStatsView";

/**
 * Statistics' door to the pane a session runs in. Whether a pane holds the
 * session is the claimant every resume surface agrees through; bringing it
 * in front closes the dialog FIRST — it would cover the pane — and then
 * shows the pane the way every other path of the person's does. A session no pane
 * holds any longer (it closed while the row was on screen) opens nothing.
 *
 * `held` stays the same function until the panes, or which of them are
 * blocked, change, and `reveal` always: Breakdown draws its rows anew for a
 * new one, and the app renders many times a second while agents work.
 */
export function useStatsSessions(deps: {
  storeId?: (agent: string) => string;
  projects: readonly { id: string; panes: Pane[] }[];
  blocked: Readonly<Record<string, string>>;
  closeStats(): void;
  showPane(projectId: string, paneId: string): void;
}): StatsSessions {
  const { storeId, projects, blocked } = deps;
  const claimantOf = useCallback(
    (session: SessionClaimKey) => sessionClaimant(projects, session, (paneId) => paneId in blocked, storeId),
    [projects, blocked, storeId],
  );
  const held = useCallback((session: SessionClaimKey) => claimantOf(session) !== null, [claimantOf]);
  const latest = useRef({ claimantOf, closeStats: deps.closeStats, showPane: deps.showPane });
  latest.current = { claimantOf, closeStats: deps.closeStats, showPane: deps.showPane };
  const reveal = useCallback((session: SessionClaimKey) => {
    const { claimantOf, closeStats, showPane } = latest.current;
    const claimant = claimantOf(session);
    if (claimant === null) return;
    closeStats();
    showPane(claimant.projectId, claimant.pane.id);
  }, []);
  return { held, reveal };
}
