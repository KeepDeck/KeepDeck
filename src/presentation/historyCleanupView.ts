/**
 * What Settings → Storage says of a cleanup of the terminals' history: what
 * may be done now, what is running, and what the last cleanups came to — in
 * words, from the app's codes. Nothing here promises the bytes a cleanup
 * freed: a size of zero is no success of its own, the terminals' answers
 * are; what remains is what the core published, or unknown. An answer tells
 * of its own terminal's history, never of the files on the disk: those are
 * the remainder's to tell.
 */
import type { Cleanup } from "../ipc/generated/terminal/Cleanup";
import { byCount, counted } from "./countWords";
import type { StorageRead } from "./historyStorageView";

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

export interface CleanupNote {
  text: string;
  warn: boolean;
}

export interface CleanupView {
  /** An open terminal has history beyond files already marked for removal. */
  canClear: boolean;
  /** The worker finished and reported failed removals. */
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
    "Each terminal's live screen and latest output stay. " +
    "Older lines may disappear even while you are viewing them.",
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
  if (state.clear !== null) notes.push(...clearNotes(state.clear));
  // What remains: the size asked since, which counts what the core removed on
  // its own; until it comes, what the cleanup itself was told.
  const remainder = state.remainder;
  const stuck = now !== null ? now.total.stuck : remainder?.kind === "known" ? remainder.stuck : 0;
  const held = now !== null ? now.total.held : remainder?.kind === "known" ? remainder.held : 0;
  const unknown = remainder?.kind === "unknown" && (now === null || now.cleaning);
  if (unknown) {
    notes.push({ text: "What remains on disk is not known.", warn: true });
  }
  if (!unknown && stuck > 0) {
    notes.push({ text: "Some history files are still on disk: they could not be removed.", warn: true });
  }
  // Files waiting for a read are ordinary between cleanups; said only of one.
  if (remainder !== null && held > 0) {
    notes.push({ text: "Some files go once the reads still using them finish.", warn: false });
  }
  return {
    canClear:
      now !== null &&
      !now.cleaning &&
      now.sessions.some(({ leaving, usage }) => !leaving && usage.bytes > usage.pending),
    canRetry: now !== null && !now.cleaning && now.total.stuck > 0,
    running: null,
    notes,
  };
}

/** What the terminals answered the last clear, a note for each answer given,
 * with how many gave it: one's success never speaks for the others. */
function clearNotes({ open, applied, notApplied, kept }: ClearOutcome): CleanupNote[] {
  // None was open, or each closed before it answered: the counts do not tell
  // which, so neither is said.
  if (open === 0) return [{ text: "No terminal confirmed clearing its history.", warn: false }];
  const notes: CleanupNote[] = [];
  if (applied > 0) {
    notes.push({ text: `Old history cleared from ${counted(applied, "terminal")}.`, warn: false });
  }
  if (notApplied > 0) {
    const were = byCount(notApplied, "was", "were");
    const their = byCount(notApplied, "its", "their");
    notes.push({
      text: `${counted(notApplied, "terminal")} ${were} busy and kept ${their} history. Try clearing again.`,
      warn: true,
    });
  }
  // It may have none on the disk, or have it behind lines in memory alone.
  const nothing = open - applied - notApplied;
  if (nothing > 0) {
    notes.push({ text: `${counted(nothing, "terminal")} had nothing that could be cleared.`, warn: false });
  }
  if (kept) {
    notes.push({
      text: "Some old history stays on disk: it sits behind lines kept only in memory.",
      warn: false,
    });
  }
  return notes;
}
