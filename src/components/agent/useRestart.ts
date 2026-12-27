import { useEffect, useRef, useState } from "react";
import type { StartAfterExit } from "../../presentation/paneExitView";
import type { IntentOutcome } from "../../domain/lifecycle";
import { intentOutcomeText, restartOutcomeText } from "../../presentation/lifecycleWords";

/**
 * The restart card's own state machine.
 *
 * Three pieces of state, a ref, and two rules that are easy to get wrong and
 * invisible when they are — which is why it is a hook rather than twenty
 * lines inside a 600-line render, where nothing could reach it without
 * mounting the whole pane.
 *
 * Rule one: a restart the machine took on remounts the pane through its
 * epoch, so the spinner is cleared by the remount and NOT by the promise. A
 * restart it refused — the pane was stopped, closing or still being created
 * — resolves without a remount, so treating "resolved" as "restarted" leaves
 * the card promising a restart that is not coming. Only an accepted one
 * keeps the spinner; one the machine never answered may be tried again.
 *
 * Rule two: a pane that stops keeps its component MOUNTED — suspending and
 * resuming bump no epoch, unlike a restart — so this state would otherwise
 * outlive the process it describes. An exited pane parked and then resumed
 * would paint "Agent exited" over a live terminal, with a Restart button
 * that kills the session the user just brought back.
 */
export interface RestartState {
  /** A restart is in flight; both choices stay inert until it settles. */
  restarting: boolean;
  /** The last attempt failed or went unanswered, so the user may try again. */
  restartFailed: boolean;
  /** Why the machine refused the last attempt, in its words; null when it
   * did not refuse. A refusal said, never a card gone quiet. */
  refusal: string | null;
  /** Ask for one. Ignored while another is in flight, or with no handler. */
  restart(mode: StartAfterExit): void;
}

export function useRestart(
  onRestart: ((mode: StartAfterExit) => Promise<IntentOutcome>) | undefined,
  /** Whether the pane is idle — any truthy value resets the machine, because
   * a pane that stopped has no restart in flight to describe. */
  idle: unknown,
  freshOnly = false,
): RestartState {
  const inFlight = useRef<{ mode: StartAfterExit } | null>(null);
  const [restarting, setRestarting] = useState(false);
  const [restartFailed, setRestartFailed] = useState(false);
  const [refusal, setRefusal] = useState<string | null>(null);

  useEffect(() => {
    // A changed binding can end an accepted Start before Release. The
    // old component then stays mounted with only a new session available.
    if (!idle && !(freshOnly && inFlight.current?.mode === "start")) return;
    inFlight.current = null;
    setRestarting(false);
    setRestartFailed(false);
    setRefusal(null);
  }, [idle, freshOnly]);

  const restart = (mode: StartAfterExit) => {
    if (!onRestart || inFlight.current) return;
    const request = { mode };
    inFlight.current = request;
    setRestarting(true);
    setRestartFailed(false);
    setRefusal(null);

    const recover = () => {
      if (inFlight.current !== request) return;
      inFlight.current = null;
      setRestarting(false);
      setRestartFailed(true);
    };
    const settle = (outcome: IntentOutcome) => {
      if (inFlight.current !== request) return;
      if (outcome.kind === "accepted") return;
      if (outcome.kind === "unanswered") return recover();
      inFlight.current = null;
      setRestarting(false);
      setRefusal(mode === "fresh" ? restartOutcomeText(outcome, mode) : intentOutcomeText(outcome));
    };
    try {
      void Promise.resolve(onRestart(mode)).then(settle, recover);
    } catch {
      recover();
    }
  };

  return { restarting, restartFailed, refusal, restart };
}
