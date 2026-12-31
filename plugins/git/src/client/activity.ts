import type { GitBranchAction, GitRemoteAction, GitIntegrationKind, GitConflictAction, GitConflictOutcome, GitSyncResult,
  GitStashKind, GitFailure, GitIndexAction, GitIndexRecovery, GitIndexResult, GitIndexSelection, GitWorktreeAction } from "@keepdeck/plugin-api";
import { headUnavailable } from "./names";

export const traceProblems = {
  traceTooLarge: "This file or its history exceeds the size limit.",
  traceUnsupported: "This view isn’t available for this file at the selected revision.",
};

export const rangeProblems = {
  rangeNoBase: "No common ancestor in the local history.",
  rangeMultipleBases: "There are several common bases. Choose a starting commit.",
  rangeTooLarge: "This comparison exceeds the file or byte limit.",
  rangeUnsupported: "Can’t compare this checkout. Check for conflicts, submodules or unsupported filters.",
  recoveryDestination: "Choose a writable folder outside any Git repository.",
  recoveryIncomplete: "Export incomplete. Some files may remain in the new KeepDeck folder. The original recovery point is intact.",
  patchDestination: "Couldn’t create the patch. Choose a new file in a writable folder.",
};

export const worktreeRefusals = {
  worktreeMain: "The main worktree can’t be moved, locked or removed.",
  worktreeLocked: "Unlock this worktree before moving or removing it.",
  worktreeDestination: "Choose an available parent and enter one new directory name.",
  worktreeExists: "A file or worktree already occupies this path.",
  worktreeUnsupported: "This worktree is unavailable or in use. Check its files and running agents.",
  worktreePathUnresolved: "A protected folder could not be resolved. Check for broken links in workspace and team paths, including archived workspaces.",
  worktreeArchived: "Restore the archived workspace for this folder before opening it.",
};

export const worktreeLabels = {
  create: "Create worktree", detach: "Create detached worktree", move: "Move worktree",
  lock: "Lock worktree", unlock: "Unlock worktree", remove: "Remove worktree",
} satisfies Record<GitWorktreeAction["kind"], string>;

export function worktreeOperation(kind: GitWorktreeAction["kind"]) {
  return `worktree.${kind}` as const;
}

const tagRefusals = {
  tagInvalid: "Enter a valid tag name.",
  tagExists: "A tag with this name already exists.",
  tagMessage: "Enter a tag message up to 64 KiB.",
  tagSigning: "This repository requires signed tags. Create this tag with Git in a terminal.",
  tagIdentity: "Set your Git name and email before creating an annotated tag.",
  tagUnsupported: "This tag or repository configuration isn’t supported here.",
};

export const remoteRefusals = {
  remoteCredentials: "Couldn’t authenticate. Check the credentials or keys available for this address.",
  remoteCancelled: "Connection approval withdrawn. Cleanup may still be in progress.",
  remoteTooLarge: "The remote returned too many references to check.",
  cloneEntryLimit: "The clone contains more than 100,000 files and folders. No files were installed.",
  clonePathLimit: "The clone’s relative paths total more than 8 MiB. No files were installed.",
  cloneListingLimit: "Git’s file list, including metadata, exceeds 8 MiB. No files were installed.",
  remoteTimeout: "The remote didn’t respond in time.",
  remoteFailed: "Couldn’t read references. Check the address, network and access permissions.",
  remoteInvalid: "Enter a valid remote name.",
  remoteUrl: "Use a supported HTTPS or SSH address without credentials or URL parameters.",
  remoteExists: "That remote name or tracking namespace is already in use.",
  remoteAlreadyCurrent: "The server already has this exact version.",
  pullDiverged: "Branches have diverged. Choose Merge or Rebase under the Pull arrow, then click Pull. Review pull is optional.",
  pullPublished: "Rebasing could rewrite published commits. Choose Review pull to inspect the history or Merge to keep commit IDs.",
  pushNeedsFetch: "Fetch the remote branch before comparing it with your commits.",
  remoteMissing: "The server didn’t advertise this reference. Nothing was deleted.",
  remoteMismatch: "The remote reference points to a different object. No changes were sent.",
  pushHooks: "A pre-push hook requires Git in a terminal.",
  pushSigning: "This push requires signing. Use Git in a terminal.",
  pushDiverged: "The remote branch has commits missing from your local branch. Nothing was sent. Choose Review outgoing commits under the Push arrow.",
  pushRejected: "The remote rejected the update. Check the destination and permissions.",
  remotePruneHead: "Pruning would remove the target of the remote’s default branch. Fetch without pruning or update its HEAD first.",
  remoteUnsupported: "This remote configuration can’t be changed safely here.",
};

export const remoteLabels = {
  setUpstream: "Set upstream", unsetUpstream: "Unset upstream", forgetTracking: "Delete local tracking ref",
  add: "Add remote", setUrl: "Edit remote URLs", rename: "Rename remote", remove: "Remove remote",
} satisfies Record<GitRemoteAction["kind"], string>;

// Branch and remote renames have different consequences in the activity log.
export function remoteOperation(kind: GitRemoteAction["kind"]) {
  return kind === "rename" ? "renameRemote" : kind;
}

const branchRefusals = {
  branchInvalid: "Enter a valid local branch name.",
  branchExists: "A branch with that name already exists.",
  branchActive: "This branch is checked out here. Switch to another branch first.",
  branchUnmerged: "This branch has unmerged commits. Merge them before deleting it.",
  branchOccupied: "This branch is checked out in another working directory.",
  branchReserved: "This branch is reserved by a workspace or team.",
};

export const branchLabels = {
  create: "Create branch", restore: "Save as new branch", rename: "Rename branch", switch: "Check out branch",
  delete: "Delete branch", detach: "Detach HEAD",
} satisfies Record<GitBranchAction["kind"], string>;

const resolutionRefusals = {
  operationDirty: "Local edits could be overwritten. Inspect the working tree before proceeding.",
  externalFilter: "An external Git filter is blocking this operation. KeepDeck won’t run filters such as Git LFS to check or update files. If you trust this repository, use Git in a terminal, then refresh Git.",
  operationUnsupported: "This operation needs manual attention. Check Git settings and finish in a terminal.",
  operationUnresolved: "Resolve all conflicts before continuing.",
  resolutionUnsupported: "This conflict can’t be edited here.",
  resolutionTooLarge: "The conflict or result is too large for this editor.",
};

export const indexRefusals = {
  resetStorageFull: "Recovery storage is full. Existing points are still available.",
  indexJournal: "Couldn’t save the recovery record. The index was left unchanged.",
  indexTooLarge: "Selection or index too large. Try fewer files or use Git in a terminal.",
  indexUnsupported: "Unsupported selection. Check the files and Git attributes.",
};

type Receipt = Extract<GitIndexRecovery, { kind: "receipt" }>;
type Outcome = GitIndexResult | GitFailure;

const commitRefusals = {
  commitSigning: "Couldn’t sign. Check that the matching Ed25519 key is available in your SSH agent.",
  commitCancelled: "Commit cancelled. Your draft is still here.",
  commitUnsupported: "Commit blocked. Check hooks, signing and operations in progress.",
  commitIdentity: "Set your Git user.name and user.email before committing.",
  commitMessage: "Enter a commit message of up to 64 KiB without NUL characters.",
};

export const sharedProblems = {
  ...tagRefusals,
  ...rangeProblems,
  ...traceProblems,
  ...worktreeRefusals,
  ...remoteRefusals,
  ...branchRefusals,
  ...indexRefusals,
  ...commitRefusals,
  ...resolutionRefusals,
  headUnavailable,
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

export const stashLabels = {
  saveStash: "Save stash", applyStash: "Apply stash", popStash: "Pop stash", dropStash: "Drop stash",
} satisfies Record<GitStashKind, string>;

export type Operation = "clearRewrite" | "discard" | "restoreDiscard" | "reset" | "restoreReset" | "initSubmodule" | "updateSubmodule" | GitStashKind | "createTag" | "deleteTag" | "publishBranch" | "forceBranch" | "publishTag" | "deleteRemoteTag" | "deleteRemoteBranch" | "fetch" | GitConflictAction["kind"] | GitIntegrationKind | GitBranchAction["kind"]
  | "pull" | "initRepository" | "cloneRepository" | ReturnType<typeof remoteOperation | typeof worktreeOperation>;

interface OperationEntry {
  id: number;
  at: number;
  action: "operation";
  command: Operation;
  previousHead?: string;
  stashOid?: string;
  fetchRemote?: string;
  sync?: GitSyncResult;
  submodule?: { path?: string; oid: string };
  observation?: Pick<Extract<GitIndexRecovery, { kind: "integration" }>, "observed" | "index">;
  outcome: GitConflictOutcome | GitFailure | "failed";
  receiptId?: string;
  recovered?: Receipt["status"];
}

export type Entry = IndexEntry | OperationEntry | {
  id: number;
  at: number;
  action: "commit";
  outcome: "applied" | "unknown" | "failed" | GitFailure;
  oid?: string;
  recovered?: Receipt["status"];
  index?: Extract<GitIndexRecovery, { kind: "commit" }>["index"];
  receiptId?: string;
};

function commandId(receipt?: GitIndexRecovery) {
  if (!receipt || receipt.kind === "unavailable") return undefined;
  return receipt.kind === "fetch" || receipt.kind === "integration" ? receipt.sync?.id ?? receipt.id : receipt.id;
}

// One budget across every checkout visited by the view. Never retain a
// snapshot, command line, error text or list of paths in a receipt.
export function createActivity() {
  let serial = 0;
  const recent: { target: string; entry: Entry; bound: boolean }[] = [];
  function record(target: string, entry: Entry) {
    const found = entry.receiptId && recent.find(item => item.target === target && item.entry.receiptId === entry.receiptId);
    if (found) {
      // The durable fetch receipt has a digest only. Preserve the display
      // name for this session regardless of which reply arrives first.
      const fetchRemote = entry.action === "operation" && found.entry.action === "operation"
        ? entry.fetchRemote ?? found.entry.fetchRemote : undefined;
      // A matching journal entry can also supply the original HEAD and
      // observations that a live Pull, Continue or Skip does not carry.
      const previousHead = entry.action === "operation" && found.entry.action === "operation" &&
        entry.command === found.entry.command && (entry.command === "continue" || entry.command === "skip" || entry.command === "pull")
        ? entry.previousHead ?? found.entry.previousHead : undefined;
      const observation = entry.action === "operation" && found.entry.action === "operation" && entry.command === "pull"
        ? entry.observation ?? found.entry.observation : undefined;
      // A late reply and discovery can describe the same publication.
      // Keep a specific live error and never downgrade a known outcome.
      if (entry.recovered) {
        // Discovery supplies an earlier interruption first, then the latest
        // result, even if a live reply for that result was already recorded.
        found.bound = true;
        recent.splice(recent.indexOf(found), 1);
        recent.unshift(found);
      }
      const intermediate = found.entry.recovered && found.entry.outcome === "partial";
      if (entry.recovered ? found.entry.outcome === "unknown" || intermediate : entry.outcome !== "unknown") {
        found.entry = { ...entry, id: found.entry.id };
      }
      if (previousHead && found.entry.action === "operation") {
        found.entry = { ...found.entry, previousHead };
      }
      if (observation && found.entry.action === "operation" && found.entry.outcome === "partial") {
        found.entry = { ...found.entry, observation };
      }
      if (fetchRemote && found.entry.action === "operation" && found.entry.command === "fetch") {
        found.entry = { ...found.entry, fetchRemote };
      }
      return;
    }
    recent.unshift({ target, entry, bound: !!entry.recovered });
    if (recent.length > 50) recent.pop();
  }
  return {
    // The first checkout observation consumes the folder-only result.
    bindSetup(folder: string, checkout: string | null) {
      for (let index = recent.length - 1; index >= 0; index--) {
        const item = recent[index];
        if (item.target === folder && item.entry.action === "operation" &&
            (item.entry.command === "initRepository" || item.entry.command === "cloneRepository")) {
          if (checkout) item.target = checkout;
          else recent.splice(index, 1);
        }
      }
    },
    operation(target: string, command: Operation, outcome: OperationEntry["outcome"], receiptId?: string,
      details: Pick<OperationEntry, "previousHead" | "stashOid" | "submodule" | "fetchRemote" | "sync"> = {}) {
      record(target, { id: ++serial, at: Date.now(), action: "operation", command, outcome, receiptId, ...details });
    },
    commit(target: string, outcome: "applied" | "unknown" | GitFailure, oid?: string, receiptId?: string) {
      record(target, { id: ++serial, at: Date.now(), action: "commit", outcome, oid, receiptId });
    },
    add(target: string, action: GitIndexAction, count: number, outcome: Outcome, unit: IndexEntry["unit"] = "files", receiptId?: string) {
      record(target, { id: ++serial, at: Date.now(), action, count, outcome, unit, receiptId });
    },
    restore(target: string, recovery?: GitIndexRecovery) {
      if (!recovery || recovery.kind === "unavailable") return;
      const { at, status } = recovery;
      const outcome = status === "applied" || status === "failed" ? status : "unknown";
      const receipt = { id: ++serial, receiptId: commandId(recovery), at, recovered: status };
      if (recovery.kind === "integration" || recovery.kind === "branch") {
        const command = recovery.kind === "integration" && recovery.sync?.kind === "pull" ? "pull" : recovery.operation;
        record(target, { ...receipt, action: "operation", command, previousHead: recovery.head ?? undefined,
          observation: recovery.kind === "integration" && outcome === "unknown"
            ? { observed: recovery.observed, index: recovery.index } : undefined,
          outcome: recovery.kind === "integration" && recovery.empty ? "empty"
            : recovery.kind === "integration" && recovery.stopped
              ? recovery.rewrite ? "paused" : "conflict" : outcome === "applied" ? "completed" : outcome });
      } else if (recovery.kind === "push" || recovery.kind === "discard" || recovery.kind === "stash" || recovery.kind === "reset") {
        record(target, { ...receipt, action: "operation", command: recovery.operation,
          stashOid: recovery.kind === "stash" ? recovery.oid : undefined,
          outcome: outcome === "applied" ? "completed" : outcome });
      } else if (recovery.kind === "submodule") {
        record(target, { ...receipt, action: "operation", command: recovery.init ? "initSubmodule" : "updateSubmodule",
          submodule: { path: recovery.path, oid: recovery.oid },
          outcome: outcome === "applied" ? "completed" : outcome });
      } else if (recovery.kind === "tag") {
        record(target, { ...receipt, action: "operation", command: recovery.deleting ? "deleteTag" : "createTag",
          outcome: outcome === "applied" ? "completed" : outcome });
      } else if (recovery.kind === "fetch") {
        const { sync } = recovery;
        const incomplete = sync && (sync.kind === "pull" || !sync.last);
        record(target, { ...receipt, action: "operation", command: sync?.kind === "pull" ? "pull" : "fetch",
          outcome: outcome === "applied" ? incomplete ? "partial" : "completed" : outcome });
      } else if (recovery.kind === "remote") {
        record(target, { ...receipt, action: "operation", command: remoteOperation(recovery.operation),
          outcome: outcome === "applied" ? "completed" : outcome });
      } else if (recovery.kind === "conflict") {
        record(target, { ...receipt, action: "operation", command: recovery.action.kind, previousHead: recovery.head,
          outcome: recovery.empty ? "empty" : recovery.stopped ? "conflict" : outcome === "applied" ? "completed" : outcome });
      } else if (recovery.kind === "commit") {
        record(target, { ...receipt, action: "commit", outcome, oid: recovery.oid, index: recovery.index });
      } else {
        const { action, count, lines } = recovery;
        record(target, { ...receipt, action, count, unit: lines ? "lines" : "files", outcome });
      }
    },
    forTarget(target: string, recovery?: GitIndexRecovery, earlier?: GitIndexRecovery) {
      // Retain the binding in the bounded history so a late reply cannot
      // recreate a recovered entry under another checkout at the same path.
      const verified = commandId(recovery);
      const prior = commandId(earlier);
      return recent.filter(item => item.target === target &&
        (!item.bound || item.entry.receiptId === verified || item.entry.receiptId === prior))
        .map(item => item.entry);
    },
    clear() {
      recent.length = 0;
    },
  };
}
