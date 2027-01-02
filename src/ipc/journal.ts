import { invoke } from "@tauri-apps/api/core";
import type { JournalCleanupLine } from "./generated/lifecycle/JournalCleanupLine";

/**
 * The workspace session journal's event log (`journal.jsonl`, [F8]). Lines
 * are decoded and folded in `src/domain/journal`. The Rust side selects
 * which decoded lines can be pruned and serializes access to the file.
 */

/** Every line of the stored journal (empty on first run). */
export function loadJournal(): Promise<string[]> {
  return invoke<string[]>("journal_load");
}

/** Append encoded event lines (a single O_APPEND write, synced). */
export function appendJournal(lines: string[]): Promise<void> {
  return invoke("journal_append", { lines });
}

/** Rewrite the whole log (compaction) — atomic tmp+rename on the Rust side. */
export function compactJournal(lines: string[], expected: string[]): Promise<void> {
  return invoke("journal_compact", { expected, lines });
}

export function pruneJournal(expected: string[], decoded: JournalCleanupLine[], eligible: string[]): Promise<number> {
  return invoke("journal_prune", { expected, decoded, eligible });
}
