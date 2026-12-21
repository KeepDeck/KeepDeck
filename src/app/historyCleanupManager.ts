import { errorMessage } from "@keepdeck/plugin-api";
import { log } from "../ipc/log";
import { cleanTerminalHistory } from "../ipc/terminal";
import type { Cleanup } from "../ipc/generated/terminal/Cleanup";
import type { CleanupReport } from "../ipc/generated/terminal/CleanupReport";
import type { HistoryCleanup } from "../ipc/generated/terminal/HistoryCleanup";

/**
 * The owner of a cleanup of the terminals' history the person asks in
 * Settings → Storage — one per app, outside React, like `updateManager`, so
 * closing and opening the settings neither loses the cleanup running nor lets
 * a second one start. It keeps what the cleanup is doing and what the last
 * ones came to, in codes; the size of the history is the polling's, apart.
 *
 *   [Clear] (confirmed in the section) → `running: "clear"` → its outcome
 *   [Retry] (only failed removals)     → `running: "retry"` → its remainder,
 *                                        the last clear's outcome kept
 *
 * A terminal's answer says it asked for its files to go, not that they went:
 * what remains is what the core's worker published after its try, or unknown.
 */

/** What the terminals of the last clear answered, as counts. */
export interface ClearOutcome {
  /** Terminals that were open and answered. */
  open: number;
  /** Terminals whose oldest history on the disk was cut. */
  applied: number;
  /** Terminals that could not take the cut then — their history is as it
   * was; another clear may. */
  notApplied: number;
  /** At least one terminal left old records on the disk behind history kept
   * in memory alone. */
  kept: boolean;
}

/** What the core's worker said remains after the last cleanup's try. */
export type Remainder =
  | { kind: "unknown" }
  /** Bytes whose removal failed, and bytes that go once reads finish. */
  | { kind: "known"; stuck: number; held: number };

export interface HistoryCleanupState {
  /** The cleanup running, if one is. */
  running: Cleanup | null;
  /** The last clear's outcome, kept across retries. */
  clear: ClearOutcome | null;
  /** What remained after the last cleanup that ran. */
  remainder: Remainder | null;
  /** The last cleanup asked could not run: the terminals were not there. */
  failed: Cleanup | null;
  /** Moves at each start and end: a size asked before it is stale. */
  generation: number;
}

let state: HistoryCleanupState = {
  running: null,
  clear: null,
  remainder: null,
  failed: null,
  generation: 0,
};
const listeners = new Set<() => void>();

function apply(patch: Partial<HistoryCleanupState>): void {
  state = { ...state, ...patch };
  for (const listener of [...listeners]) listener();
}

/** Clears the oldest history on the disk of every open terminal. The
 * section asks the person first; a no-op while a cleanup runs. */
export function clearHistory(): Promise<void> {
  return run("clear");
}

/** Tries the files whose removal failed again, cutting nothing; the last
 * clear's outcome stays. A no-op while a cleanup runs. */
export function retryHistoryRemovals(): Promise<void> {
  return run("retry");
}

async function run(cleanup: Cleanup): Promise<void> {
  if (state.running !== null) return;
  apply({ running: cleanup, failed: null, generation: state.generation + 1 });
  let answer: HistoryCleanup;
  try {
    answer = await cleanTerminalHistory(cleanup);
  } catch (e) {
    log.warn("web:history", `history cleanup failed: ${errorMessage(e)}`);
    answer = { kind: "unavailable" };
  }
  if (answer.kind === "unavailable") {
    apply({
      running: null,
      failed: cleanup,
      clear: cleanup === "clear" ? null : state.clear,
      remainder: null,
      generation: state.generation + 1,
    });
    return;
  }
  const { report } = answer;
  apply({
    running: null,
    clear: cleanup === "clear" ? clearOutcome(report) : state.clear,
    remainder: remainderOf(report),
    generation: state.generation + 1,
  });
}

function clearOutcome(report: CleanupReport): ClearOutcome {
  let open = 0;
  let applied = 0;
  let notApplied = 0;
  for (const { answer } of report.answers) {
    if (answer.kind !== "cleared" || answer.cleared.kind === "closed") continue;
    open += 1;
    if (answer.cleared.kind === "applied") applied += 1;
    if (answer.cleared.kind === "notApplied") notApplied += 1;
  }
  return { open, applied, notApplied, kept: report.kept === true };
}

function remainderOf(report: CleanupReport): Remainder {
  if (report.usage === null) return { kind: "unknown" };
  const { stuck, held } = report.usage.total;
  return { kind: "known", stuck, held };
}

export function getHistoryCleanupState(): HistoryCleanupState {
  return state;
}

/** Notify on every change (the `useSyncExternalStore` contract). */
export function subscribeHistoryCleanup(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}
