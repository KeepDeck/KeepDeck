/**
 * What Settings → Storage says of a cleanup of the terminals' history: what
 * may be done now, what is running, and what the last cleanups came to — in
 * words, from the app's codes. Nothing here promises the bytes a cleanup
 * freed: a size of zero is no success of its own, the terminals' answers
 * are; what remains is what the core published, or unknown.
 */
import type { HistoryCleanupState } from "../app/historyCleanupManager";
import type { StorageRead } from "./historyStorageView";

export interface CleanupNote {
  text: string;
  warn: boolean;
}

export interface CleanupView {
  /** The history folder is ready and no cleanup runs. */
  canClear: boolean;
  /** Removals failed and still have, by a size asked since the last
   * cleanup — the core may have removed them on its own meanwhile. */
  canRetry: boolean;
  /** What runs now, or null. */
  running: string | null;
  notes: CleanupNote[];
}

/** The confirmation a clear needs, said before it runs. */
export const CLEAR_CONFIRM = {
  title: "Clear old terminal history?",
  message:
    "The oldest history kept on disk is removed for every open terminal. " +
    "Those lines leave the scrollback and search for good.\n" +
    "What each terminal shows and its latest output stay.",
  confirmLabel: "Clear history",
  cancelLabel: "Cancel",
} as const;

/** What Storage shows of the cleanup in `state`, the size as `read` last
 * answered it — `fresh` when asked since the last cleanup. */
export function cleanupView(state: HistoryCleanupState, read: StorageRead, fresh: boolean): CleanupView {
  const ready = read.kind === "answered" && read.storage.kind === "ready" ? read.storage.usage : null;
  const now = fresh ? ready : null;
  if (state.running !== null) {
    return {
      canClear: false,
      canRetry: false,
      running: state.running === "clear" ? "Clearing old history…" : "Trying the failed removals again…",
      notes: [],
    };
  }
  const notes: CleanupNote[] = [];
  if (state.failed !== null) {
    notes.push({
      text:
        state.failed === "clear"
          ? "Could not clear the history: the terminals are not available."
          : "Could not retry the removals: the terminals are not available.",
      warn: true,
    });
  }
  const clear = state.clear;
  if (clear !== null) {
    if (clear.open === 0) {
      notes.push({ text: "No terminal was open: only files left behind were removed.", warn: false });
    } else if (clear.notApplied > 0) {
      notes.push({
        text: `${clear.notApplied === 1 ? "1 terminal was" : `${clear.notApplied} terminals were`} busy and kept its history. Clear again to try.`,
        warn: true,
      });
    } else if (clear.applied > 0) {
      notes.push({ text: "Old history cleared.", warn: false });
    } else {
      notes.push({ text: "There was no old history on disk to clear.", warn: false });
    }
    if (clear.kept) {
      notes.push({
        text: "Some old history stays on disk: it sits behind lines kept only in memory.",
        warn: false,
      });
    }
  }
  // What remains: the size asked since, which counts what the core removed on
  // its own; until it comes, what the cleanup itself was told.
  const remainder = state.remainder;
  const stuck = now !== null ? now.total.stuck : remainder?.kind === "known" ? remainder.stuck : 0;
  const held = now !== null ? now.total.held : remainder?.kind === "known" ? remainder.held : 0;
  if (now === null && remainder?.kind === "unknown") {
    notes.push({ text: "What remains on disk is not known.", warn: true });
  }
  if (stuck > 0) notes.push({ text: "Some files could not be removed.", warn: true });
  // Files waiting for a read are ordinary between cleanups; said only of one.
  if (remainder !== null && held > 0) {
    notes.push({ text: "Some files go once the reads still using them finish.", warn: false });
  }
  return {
    canClear: ready !== null,
    canRetry: now !== null && now.total.stuck > 0,
    running: null,
    notes,
  };
}
