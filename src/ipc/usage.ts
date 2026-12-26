import { invoke } from "@tauri-apps/api/core";
import { listen, type Event } from "@tauri-apps/api/event";
import { watchIpcCallback } from "./ipcCallbacks";
import type { StoreRow, TailWatch } from "@keepdeck/plugin-api";
import type { BridgeReport } from "./bridgeReport";
import type { SessionId } from "./generated/lifecycle/SessionId";

/**
 * Usage-report events: a pane's agent process reports rate-limit windows,
 * tokens and cost through the CLI bridge (statusLine script / reporter armed
 * at spawn); the Rust watcher passes the payload through verbatim and emits
 * this event. The constant mirrors `USAGE_REPORT_EVENT` in
 * src-tauri/src/bridge/wire.rs.
 */
export const USAGE_REPORT_EVENT = "deck://usage/report";

/** Subscribe to usage reports; resolves to the unlisten function. */
export async function onUsageReport(
  handler: (report: BridgeReport) => void,
  restored: () => void,
): Promise<() => void> {
  const receive = (event: Event<BridgeReport>) => {
    // A reply already in flight for a displaced callback is not an event.
    if (event?.event === USAGE_REPORT_EVENT) handler(event.payload);
  };
  const listening = listen(USAGE_REPORT_EVENT, receive);
  // Capture the callback installed synchronously by listen, before the
  // native registration answers and other invocations can use the slot.
  const stop = watchIpcCallback(receive, restored);
  try {
    const unlisten = await listening;
    return () => {
      stop();
      unlisten();
    };
  } catch (error) {
    stop();
    throw error;
  }
}

/** Everything the core is told about one tail as it arms it — every field
 * an answer only this side has. */
export interface TailArming {
  /** The session's store. */
  path: string;
  /** The agent whose pane this is. Reports ride under it, and it is passed
   * from HERE because this is the side that knows which pane belongs to
   * which plugin — the backend has no way to tell and no business guessing. */
  agent: string;
  /** The session the binding named for this store. Every report the tail
   * sends says so, and its calls are booked under it — even when they land
   * after the pane moved on to another session. */
  session: string;
  /** The pane's agent's own declaration of which records to carry out of its
   * store — both lanes of it, the numbers and the turn edges. The backend
   * applies these without reading them: it compares the keys it is given and
   * copies the ones it is named. An empty list carries NOTHING; there are no
   * readings of the host's own left behind them. */
  watches: readonly TailWatch[];
  /** A directory of files contributing to the same session, when the agent's
   * dialect named one. Listed each poll: the files appear as the work that
   * writes them starts. */
  siblings: string | null;
  /** From when (unix ms) the file's calls are not booked yet — the usage
   * ledger's answer for the session. A re-read carries only those; null
   * carries every call. */
  since: number | null;
}

/** Follow a pane's session file; its records arrive as reports for the
 * pane. Idempotent per pane — a rebind replaces the old tail. Answers once
 * the tail is the pane's; its catch-up reads on after.
 *
 * `terminalId` is the terminal of the accepted binding behind this tail, and
 * its reports name it. Null when no binding vouched for the store: they then
 * name none. */
export function watchSessionFile(paneId: string, tail: TailArming, terminalId: SessionId | null): Promise<void> {
  return invoke("usage_watch_session_file", { paneId, tail, terminalId });
}

/** Follow another store of the session a pane's tail follows — one a record
 * named (codex's subagent thread) and its agent found. `false` when the pane
 * has no tail to add it to. */
export function linkSessionFile(paneId: string, path: string): Promise<boolean> {
  return invoke<boolean>("usage_link_session_file", { paneId, path });
}

/** Change what a pane's armed tail carries, from where it stands: the file
 * is not read again. `false` when there was no tail to change, or the tail
 * refused because a running total would change — then only a fresh arm,
 * which re-reads the file, can be right. */
export function retargetSessionFile(
  paneId: string,
  watches: readonly TailWatch[],
): Promise<boolean> {
  return invoke<boolean>("usage_retarget_session_file", { paneId, watches });
}

/** Stop following a pane's session file (pane closed / workspace gone): once
 * this answers, nothing more of it reaches the page. */
export function unwatchSessionFile(paneId: string): Promise<void> {
  return invoke("usage_unwatch_session_file", { paneId });
}

// Resolving a codex session's rollout used to live here, as a host command
// that knew the CLI's day-partitioned tree and its filename shape. It went
// home: the agent's own plugin already walked that tree for its history
// browser, and a store's layout is the agent's to know. What the host asks
// now is the dialect — see `SessionTailDialect.follow`.

/** What is at the end of a session's files, read once with nobody following
 * them. */
export interface EndRead {
  /** All there is was read; the session's own file is not there; or one of
   * them could not be read, or not to its end. */
  ended: "whole" | "gone" | "failed";
  /** The calls, as a tail that arms there would report them. */
  reports: unknown[];
}

/** Read the calls of a session's files from `tail.since` on, and nothing
 * else of them. It takes its time. */
export function readSessionEnd(tail: TailArming): Promise<EndRead> {
  return invoke("usage_read_end", { tail });
}

/** Every row of one store its declaration names, in the file's order; none of
 * a file that is gone. The file is only read. */
export function readEveryRow(path: string, watches: readonly TailWatch[]): Promise<StoreRow[]> {
  return invoke("usage_read_every_row", { path, watches });
}

/** The file a session's totals were saved in, if they were. */
export function savedTotals(sessionId: string): Promise<string | null> {
  return invoke("usage_saved_totals", { sessionId });
}

/** One record a cold read carried, with the instant it claims for itself. */
export interface ColdRecord {
  event: unknown;
  /** The record's own ISO time or unix milliseconds when it carries one;
   * the file's mtime otherwise. */
  sourceAt?: string | number;
}

/** What one cold read found, and how old the file it came from is. */
export interface ColdRead {
  records: ColdRecord[];
  mtimeMs: number;
}

/** Read one store ONCE, from the beginning, with nobody following it — the
 * boot catch-up over a file this deck never watched being written.
 *
 * The answer is the same collapse a live arming produces, so one normalizer
 * reads a cold store and a live one without being told which. Null when the
 * file carries nothing the declaration asked for, which is how a caller
 * knows to try the next candidate. WHICH files are candidates is the agent's
 * to say — see `UsageTail.sweep`. */
export function readStoreCold(
  path: string,
  watches: readonly TailWatch[],
): Promise<ColdRead | null> {
  return invoke("usage_read_store_cold", { path, watches });
}
