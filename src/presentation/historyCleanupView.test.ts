import { describe, expect, it } from "vitest";
import type { ClearOutcome, HistoryCleanupState } from "../app/historyCleanupManager";
import { cleanupView } from "./historyCleanupView";
import type { StorageRead } from "./historyStorageView";

const LOADING: StorageRead = { kind: "loading" };
const KEPT = "Some old history stays on disk: it sits behind lines kept only in memory.";
const STUCK = "Some history files are still on disk: they could not be removed.";

/** What is said, before a new size comes, of a clear that came to `clear`. */
function said(clear: Partial<ClearOutcome>, state: Partial<HistoryCleanupState> = {}): string[] {
  const outcome = { open: 0, applied: 0, notApplied: 0, kept: false, ...clear };
  const cleaned: HistoryCleanupState = {
    running: null,
    clear: outcome,
    remainder: { kind: "known", stuck: 0, held: 0 },
    failed: null,
    generation: 2,
    ...state,
  };
  return cleanupView(cleaned, LOADING, false).notes.map((note) => note.text);
}

describe("what a clear came to", () => {
  it("counts the terminals cleared", () => {
    expect(said({ open: 1, applied: 1 })).toEqual(["Old history cleared from 1 terminal."]);
    expect(said({ open: 3, applied: 3 })).toEqual(["Old history cleared from 3 terminals."]);
  });

  it("tells the busy terminals to be cleared again", () => {
    expect(said({ open: 1, notApplied: 1 })).toEqual([
      "1 terminal was busy and kept its history. Try clearing again.",
    ]);
    expect(said({ open: 2, notApplied: 2 })).toEqual([
      "2 terminals were busy and kept their history. Try clearing again.",
    ]);
  });

  it("tells the cleared, the busy and those with nothing to clear apart", () => {
    expect(said({ open: 6, applied: 3, notApplied: 1, kept: true })).toEqual([
      "Old history cleared from 3 terminals.",
      "1 terminal was busy and kept its history. Try clearing again.",
      "2 terminals had nothing that could be cleared.",
      KEPT,
    ]);
  });

  it("does not say there is no history where some is kept", () => {
    expect(said({ open: 1, kept: true })).toEqual(["1 terminal had nothing that could be cleared.", KEPT]);
  });

  it("says neither that none was open nor that files went when none answered", () => {
    expect(said({ open: 0 })).toEqual(["No terminal confirmed clearing its history."]);
  });

  it("tells what is left on the disk beside what was cleared", () => {
    const cleared = "Old history cleared from 1 terminal.";
    const applied = { open: 1, applied: 1 };
    expect(said(applied, { remainder: { kind: "known", stuck: 10, held: 0 } })).toEqual([cleared, STUCK]);
    expect(said(applied, { remainder: { kind: "unknown" } })).toEqual([
      cleared,
      "What remains on disk is not known.",
    ]);
  });
});
