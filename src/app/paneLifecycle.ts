import type { AgentStatusTracker } from "./agentStatusTracker";
import type { MailManager } from "./mail";
import type { PaneAttribution } from "./paneAttribution";
import type { PaneModels } from "./paneModels";
import type { PaneUsageStore } from "./paneUsage";

/**
 * The one owner of "this pane's per-process state starts over" — the sequence
 * every lifecycle point was hand-assembling per store. Four holders now:
 * what the agent said of its usage, its model and its activity, and the
 * attribution ledger. They
 * must retire together. The split has already produced a real bug once — the
 * session-generation site cleared usage but kept the dead conversation's
 * activity, so a `/clear` left the pane wearing last conversation's "Rate
 * limited" — and attribution joining them is the same hazard: a pane whose
 * process retired without its ledger being cleared would refuse its OWN next
 * session as a second start.
 *
 * Constructed in the runtime over the holders it retires — each reaches it as
 * a value, never as importable module state.
 */
export interface PaneLifecycle {
  /** The pane's process is retiring (restart, suspend, close, exit):
   * whatever its telemetry said is no longer a fact about the pane. */
  retire(paneId: string): void;
  /** The pane's agent minted a NEW session generation (`/clear`, a fresh
   * rollout): last generation's telemetry must not survive into this one.
   * Call on an actual generation change — the usage half keeps a
   * same-session report that merely overtook its binding, and the activity
   * half keeps only what a change of conversation leaves true (the agent at
   * its prompt — `acrossSessionChange`). */
  beginSession(paneId: string, sessionId: string): void;
  /** The pane's agent left its conversation for NONE yet (opencode's `/new`
   * before the first prompt): the old generation's telemetry is no fact
   * about the pane, and whatever the deck had told the agent is gone with
   * it — the next conversation starts from nothing. */
  endSession(paneId: string): void;
}

/** What each holder is asked when a pane starts over — exactly that, so a
 * holder gaining a duty here shows in every place that stands one in. */
export type LifecycleUsage = Pick<PaneUsageStore, "clearPane" | "beginPaneSession">;
export type LifecycleModels = Pick<PaneModels, "clear" | "unbound">;
export type LifecycleTracker = Pick<AgentStatusTracker, "clear" | "sessionChanged">;
export type LifecycleAttribution = Pick<PaneAttribution, "retire">;

export function createPaneLifecycle(
  usage: LifecycleUsage,
  models: LifecycleModels,
  tracker: LifecycleTracker,
  attribution: LifecycleAttribution,
  /** The mail owner, looked up rather than held: it exists only while the
   * feature is switched on, and a reference captured here would outlive a
   * toggle. Null is the ordinary case, not an error. */
  mail: () => MailManager | null = () => null,
  /** Told when a pane's agent starts a conversation that remembers nothing
   * of the last one. Anything the deck had said to it is gone with the old
   * generation, which is a different fact from telemetry going stale. */
  onSessionBegan: (paneId: string) => void = () => {},
): PaneLifecycle {
  return {
    retire(paneId) {
      usage.clearPane(paneId);
      models.clear(paneId);
      tracker.clear(paneId);
      // A NEW process may bind a fresh session — it is the pane's own again.
      attribution.retire(paneId);
      // Delivery spacing described the process that just retired. The pane's
      // queued and delivered mail is addressed to the PANE and survives.
      mail()?.clear(paneId);
    },
    beginSession(paneId, sessionId) {
      usage.beginPaneSession(paneId, sessionId);
      tracker.sessionChanged(paneId);
      onSessionBegan(paneId);
    },
    endSession(paneId) {
      usage.clearPane(paneId);
      // Kept by conversation, so what was said of the old one stays its own.
      models.unbound(paneId);
      tracker.sessionChanged(paneId);
      // Told now, not at the next binding: a binding after none has no
      // previous session to differ from, and would say nothing.
      onSessionBegan(paneId);
    },
  };
}
