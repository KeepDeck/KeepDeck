import type { GitIntegrationKind, GitConflictAction, GitConflictOutcome, GitFailure, GitIndexAction, GitIndexRecovery, GitIndexResult, GitIndexSelection } from "@keepdeck/plugin-api";

export const resolutionRefusals = {
  operationDirty: "Local edits could be overwritten. Inspect the working tree before proceeding.",
  operationUnsupported: "This operation needs manual attention. Check Git settings and finish in a terminal.",
  operationUnresolved: "Resolve all conflicts before continuing.",
  resolutionUnsupported: "This conflict can’t be edited here.",
  resolutionTooLarge: "The conflict or result is too large for this editor.",
};

export const indexRefusals = {
  indexJournal: "Couldn’t save the recovery record. The index was left unchanged.",
  indexTooLarge: "Selection or index too large. Try fewer files or use Git in a terminal.",
  indexUnsupported: "Unsupported selection. Check the files and Git attributes.",
};

type Receipt = Extract<GitIndexRecovery, { kind: "receipt" }>;
type Outcome = GitIndexResult | GitFailure;

export const commitRefusals = {
  commitUnsupported: "Commit blocked. Check hooks, signing and operations in progress.",
  commitIdentity: "Set your Git user.name and user.email before committing.",
  commitMessage: "Enter a commit message of up to 64 KiB without NUL characters.",
};

interface IndexEntry {
  id: number;
  at: number;
  action: GitIndexAction;
  count: number;
  unit: GitIndexSelection["kind"];
  outcome: Outcome | "failed";
  receiptId?: string;
  recovered?: Receipt["status"];
}

interface ConflictEntry {
  id: number;
  at: number;
  action: "conflict";
  command: GitConflictAction["kind"] | GitIntegrationKind;
  previousHead?: string;
  outcome: GitConflictOutcome | GitFailure | "failed";
  receiptId?: string;
  recovered?: Receipt["status"];
}

export type Entry = IndexEntry | ConflictEntry | {
  id: number;
  at: number;
  action: "commit";
  outcome: "applied" | "unknown" | "failed" | GitFailure;
  oid?: string;
  recovered?: Receipt["status"];
  index?: Extract<GitIndexRecovery, { kind: "commit" }>["index"];
  receiptId?: string;
};

// One budget across every checkout visited by the view. Never retain a
// snapshot, command line, error text or list of paths in a receipt.
export function createActivity() {
  let serial = 0;
  const recent: { target: string; entry: Entry; bound: boolean }[] = [];
  function record(target: string, entry: Entry) {
    const found = entry.receiptId && recent.find(item => item.target === target && item.entry.receiptId === entry.receiptId);
    if (found) {
      // A late reply and discovery can describe the same publication.
      // Keep a specific live error and never downgrade a known outcome.
      found.bound ||= !!entry.recovered;
      if (entry.recovered ? found.entry.outcome === "unknown" : entry.outcome !== "unknown") {
        found.entry = { ...entry, id: found.entry.id };
      }
      return;
    }
    recent.unshift({ target, entry, bound: !!entry.recovered });
    if (recent.length > 50) recent.pop();
  }
  return {
    operation(target: string, command: ConflictEntry["command"], outcome: ConflictEntry["outcome"], receiptId?: string, previousHead?: string) {
      record(target, { id: ++serial, at: Date.now(), action: "conflict", command, outcome, receiptId, previousHead });
    },
    commit(target: string, outcome: "applied" | "unknown" | GitFailure, oid?: string, receiptId?: string) {
      record(target, { id: ++serial, at: Date.now(), action: "commit", outcome, oid, receiptId });
    },
    add(target: string, action: GitIndexAction, count: number, outcome: Outcome, unit: IndexEntry["unit"] = "files", receiptId?: string) {
      record(target, { id: ++serial, at: Date.now(), action, count, outcome, unit, receiptId });
    },
    restore(target: string, recovery?: GitIndexRecovery) {
      if (!recovery || recovery.kind === "unavailable") return;
      const { id, at, status } = recovery;
      const outcome = status === "applied" || status === "failed" ? status : "unknown";
      const receipt = { id: ++serial, receiptId: id, at, recovered: status };
      if (recovery.kind === "integration") {
        record(target, { ...receipt, action: "conflict", command: recovery.operation, previousHead: recovery.head,
          outcome: outcome === "applied" ? "completed" : outcome });
      } else if (recovery.kind === "conflict") {
        record(target, { ...receipt, action: "conflict", command: recovery.action.kind,
          outcome: outcome === "applied" ? "completed" : outcome });
      } else if (recovery.kind === "commit") {
        record(target, { ...receipt, action: "commit", outcome, oid: recovery.oid, index: recovery.index });
      } else {
        const { action, count, lines } = recovery;
        record(target, { ...receipt, action, count, unit: lines ? "lines" : "files", outcome });
      }
    },
    forTarget(target: string, recovery?: GitIndexRecovery) {
      // Retain the binding in the bounded history so a late reply cannot
      // recreate a recovered entry under another checkout at the same path.
      const verified = recovery?.kind === "unavailable" ? undefined : recovery?.id;
      return recent.filter(item => item.target === target && (!item.bound || item.entry.receiptId === verified))
        .map(item => item.entry);
    },
    clear() {
      recent.length = 0;
    },
  };
}
