import type {
  GitReviewAccessAction, GitReviewAccessAnswer, GitReviewAction, GitReviewAnswer, GitReviewFailure,
  GitReviewRoundAction, ReviewRound,
} from "./gitReview.ts";
import type { GitReviewInputAction, GitReviewInputAnswer } from "./gitReviewInput.ts";
import type { WorkspaceRef } from "./snapshots.ts";

/** Never use a decoded display label as the identity of a raw Git name. */
export type GitName = string | { bytes: number[] };

export type GitHead =
  | { kind: "unborn"; branch: GitName }
  | { kind: "branch"; branch: GitName; oid: string }
  | { kind: "detached"; oid: string };

export type GitExtent = "folder" | "checkout";

export interface GitScope {
  /** Opaque handle for this activation's current selection. */
  scope: string;
  /** Opaque journal identity for matching local UI state. Grants no access. */
  checkoutId?: string;
  extent: GitExtent;
  linked: boolean;
  head: GitHead;
  /** Last local edit observed when opening a full checkout. Never replay it. */
  recovery?: GitIndexRecovery;
  earlierRecovery?: GitIndexRecovery;
  /** Observed on open only. Never remove another writer's lock. */
  indexLocked?: boolean;
  pendingPushes?: GitPendingPush[];
}

/** Only applied and failed are confirmed. Other values describe the checkout at open. */
type PublicationStatus = "applied" | "failed" | "before" | "after" | "diverged" | "unknown";

export type GitConflictChoice = "working" | "ours" | "theirs" | "delete";
export type GitConflictAction =
  | { kind: "resolve"; index: number; choice: GitConflictChoice }
  | { kind: "continue" }
  | { kind: "skip" }
  | { kind: "abort" };
export type GitConflictOutcome = "completed" | "empty" | "paused" | "conflict" | "partial" | "unknown";

export type GitIntegrationKind = "merge" | "rebase" | "cherryPick" | "revert";

export interface GitRewriteStep {
  oid: string;
  action: "pick" | "squash" | "fixup" | "edit" | "drop";
  message: string | null;
}

export type GitRewriteRequest =
  | { kind: "plan"; steps: GitRewriteStep[] | null }
  | { kind: "acknowledge"; id: string }
  | { kind: "resume"; id: string; abort: boolean; message: string | null };

export interface GitRewritePlan {
  steps: GitRewriteStep[];
  groups: { members: string[]; message: string }[];
  acknowledge?: string;
  needsMessage?: boolean;
  resume?: { id: string; group: number; abort: boolean; stamp: string };
}

export type GitRewriteStatus =
  | { kind: "unknown" }
  | { kind: "recoverable"; id: string }
  | { kind: "paused"; id: string; branch: string; target: string; group: number; total: number;
      oid: string; message: string; conflict: boolean; blocked: boolean; canAbort: boolean; canContinue: boolean };

export interface GitIntegrationPlan {
  rewrite?: GitRewritePlan;
  scope: string;
  version: string;
  token: string;
  kind: GitIntegrationKind;
  head: string;
  branch: string;
  reference: string | null;
  target: string;
  relation: "current" | "fastForward" | "diverged" | "single";
  mainline?: string;
  commits: { oid: string; subject: string }[];
  published: boolean;
}

export type GitReflogReason = "commit" | "amend" | "checkout" | "reset" | "rebase" | "merge"
  | "cherryPick" | "revert" | "pull" | "fetch" | "branch" | "other";

export interface GitReflogEntry {
  previous: string | null;
  previousAvailable: boolean;
  /** All zeroes mark removal. Only the previous side can then be available. */
  oid: string;
  available: boolean;
  author: string | null;
  /** Time of the movement, in Unix seconds. */
  timestamp: number;
  reason: GitReflogReason;
}

export interface GitReflog {
  entries: GitReflogEntry[];
  truncated: boolean;
}

export type GitBranchAction =
  | { kind: "create"; name: string }
  | { kind: "restore"; name: string }
  | { kind: "rename"; name: string }
  | { kind: "switch" }
  | { kind: "delete" }
  | { kind: "detach" };

export interface GitBranchPlan {
  kind: "branch";
  action: GitBranchAction;
  scope: string;
  version: string;
  token: string;
  head: string | null;
  branch: string | null;
  reference: string | null;
  target: string;
}

export interface GitWorktree {
  id: string;
  path: string;
  head: string | null;
  branch: string | null;
  main: boolean;
  bare: boolean;
  locked: boolean;
  prunable: boolean;
  /** Stable evidence of a linked registration, even when HEAD changes. */
  registration?: string;
}

export interface GitProjectWorktrees {
  repositories: GitProjectRepository[];
  unavailable: string[];
}

export interface GitProjectRepository {
  folderId: string | null;
  folderPath: string;
  current: boolean;
  worktrees: GitProjectWorktree[];
}

export interface GitProjectWorktree {
  path: string;
  head: string | null;
  branch: string | null;
  main: boolean;
  locked: boolean;
  available: boolean;
  workspace: boolean;
  teams: string[];
  /** Present when this row can be opened by a trusted click in this project. */
  openId?: string;
}

export interface GitOpenedWorktree {
  scope: GitScope;
  /** Only present for a selection independent of the project's teams. */
  worktree?: {
    path: string;
    /** An attached folder with no repository in it offers its setup. */
    reopen(signal: AbortSignal): Promise<GitResult<GitScope> & { setup?: GitSetupAccess }>;
  };
}

export type GitWorktreeAction =
  | { kind: "create"; path: string; branch: string; commit: string; newBranch: boolean }
  | { kind: "detach"; path: string; commit: string }
  | { kind: "move"; id: string; path: string }
  | { kind: "lock" | "unlock" | "remove"; id: string };

export interface GitWorktreePlan {
  kind: "worktree";
  scope: string;
  version: string;
  token: string;
  action: GitWorktreeAction;
  path: string;
  head: string;
  branch: string | null;
}

export interface GitRemote {
  name: string;
  /** Null if the configuration cannot be shown safely. */
  url: string | null;
  /** Null uses the fetch URL. */
  push: string | null;
}

export type GitSubmoduleState =
  | { kind: "unknown" }
  | { kind: "uninitialized" }
  | { kind: "checkout"; oid: string; staged: boolean; unstaged: boolean; untracked: boolean;
      conflicted: boolean; nested: boolean; absorbed: boolean };

export interface GitSubmodule {
  path: GitName;
  /** Null for an unresolved gitlink in the parent index. */
  index: string | null;
  head: string | null;
  state: GitSubmoduleState;
}

export interface GitSubmoduleSelection {
  path: string;
  index: string;
  current: string | null;
  access: GitAccess | null;
}

export interface GitSubmodulePlan {
  kind: "submodule";
  scope: string;
  version: string;
  token: string;
  path: string;
  index: string;
  current: string | null;
  address: string | null;
}

export type GitRecoveryKind = "discard" | "reset";
export type GitDiscardAction = { kind: "discard"; paths: GitName[] } | { kind: "restore"; id: string };
export interface GitDiscardPoint {
  id: string;
  timestamp: number;
  count: number;
}
export interface GitDiscardImage {
  mode: number;
  bytes: number;
  digest: string;
}
export interface GitDiscardFile {
  path: GitName;
  before: GitDiscardImage | null;
  after: GitDiscardImage | null;
}
export interface GitDiscardPlan {
  kind: "discard";
  scope: string;
  token: string;
  version: string;
  operation: "discard" | "restoreDiscard";
  files: GitDiscardFile[];
}

export type GitResetMode = "soft" | "mixed" | "hard";
export type GitResetAction =
  | { kind: "reset"; oid: string; mode: GitResetMode }
  | { kind: "restore"; id: string };

export interface GitResetPoint {
  id: string;
  before: string;
  after: string;
  mode: GitResetMode;
  branch: GitName | null;
  timestamp: number;
}

export interface GitResetFile {
  path: GitName;
  head: GitStage | null;
  index: GitStage | null;
  working: GitStage | null;
  nextHead: GitStage | null;
  nextIndex: GitStage | null;
  nextWorking: GitStage | null;
}

export interface GitResetPlan {
  kind: "reset";
  scope: string;
  version: string;
  token: string;
  operation: "reset" | "restoreReset";
  mode: GitResetMode;
  branch: GitName | null;
  before: string;
  after: string;
  files: GitResetFile[];
  changes: boolean;
}

export interface GitStashKey {
  position: number;
  oid: string;
  /** Identifies this observation of the shared stack. Pass through unchanged. */
  stamp: number[];
}

export interface GitStashEntry {
  key: GitStashKey;
  message: string;
  timestamp: number;
}

export type GitStashAction =
  | { kind: "save"; indices: number[]; message: string }
  | { kind: "apply"; key: GitStashKey; index: boolean; pop: boolean }
  | { kind: "drop"; key: GitStashKey };

export type GitStashKind = "saveStash" | "applyStash" | "popStash" | "dropStash";

export interface GitStashFile {
  path: GitName;
  base: GitStage | null;
  index: GitStage | null;
  working: GitStage | null;
  untracked: boolean;
}

export interface GitStashPlan {
  kind: "stash";
  scope: string;
  version: string;
  token: string;
  operation: GitStashKind;
  oid: string;
  files: GitStashFile[];
  /** A nonempty list prevents confirmation. */
  conflicts: GitName[];
  /** Restoring only the working tree would miss a distinct staged image. */
  retains: boolean;
}

export interface GitTag {
  name: string;
  oid: string;
  commit: string;
  message: string | null;
}

export type GitTagAction =
  | { kind: "create"; name: string; commit: string; message: string | null }
  | { kind: "delete"; name: string; oid: string };

export interface GitTagPlan {
  kind: "tag";
  scope: string;
  version: string;
  token: string;
  tag: GitTag;
  deleting: boolean;
}

export type GitRemoteAction =
  | { kind: "add"; name: string; url: string; push: string | null }
  | { kind: "setUrl"; name: string; url: string; push: string | null }
  | { kind: "rename"; name: string; newName: string }
  | { kind: "remove"; name: string }
  | { kind: "setUpstream"; branch: string; remote: string; merge: string }
  | { kind: "unsetUpstream"; branch: string }
  | { kind: "forgetTracking"; remote: string; merge: string };

export interface GitRemotePlan {
  kind: "remote";
  scope: string;
  version: string;
  token: string;
  action: GitRemoteAction;
  tracking?: {
    localOid: string | null;
    before: { reference: string; oid: string | null } | null;
    after: { reference: string; oid: string | null } | null;
  };
  oldUrl: string | null;
  oldPush: string | null;
  branches: string[];
  refs: string[];
}

type GitSyncReceipt = { kind: "fetchAll"; id: string; last: boolean } | { kind: "pull"; id: string };

export type GitIndexRecovery =
  | { kind: "submodule"; id: string; at: number; init: boolean; oid: string; path?: string; status: PublicationStatus }
  | { kind: "discard"; id: string; at: number; operation: GitDiscardPlan["operation"]; point: string; status: PublicationStatus }
  | { kind: "reset"; id: string; at: number; operation: GitResetPlan["operation"]; mode: GitResetMode;
    before: string; after: string; point: string; status: PublicationStatus }
  | { kind: "stash"; id: string; at: number; operation: GitStashKind; oid: string; status: PublicationStatus }
  | { kind: "tag"; id: string; at: number; deleting: boolean; status: PublicationStatus }
  | { kind: "push"; id: string; at: number; operation: "publishBranch" | "publishTag" | "deleteRemoteTag" | "deleteRemoteBranch"; status: PublicationStatus }
  | { kind: "fetch"; sync?: GitSyncReceipt; id: string; at: number; status: PublicationStatus }
  | { kind: "remote"; id: string; at: number; operation: GitRemoteAction["kind"]; status: PublicationStatus }
  | { kind: "branch"; id: string; at: number; operation: GitBranchAction["kind"]; head: string | null;
    target: string; status: PublicationStatus }
  | { kind: "integration"; sync?: GitSyncReceipt; rewrite?: string; empty?: boolean; id: string; at: number; stopped: boolean; operation: GitIntegrationKind; head: string;
    target: string; status: PublicationStatus; observed: "original" | "target" | "other" | "unknown";
    index: "same" | "changed" | "unknown" }
  | { kind: "conflict"; head?: string; empty?: boolean; id: string; at: number; stopped: boolean; action: GitConflictAction; status: PublicationStatus }
  | { kind: "unavailable" }
  | {
    kind: "commit";
    id: string;
    at: number;
    oid: string;
    status: PublicationStatus;
    index: "same" | "changed" | "unknown";
  }
  | {
    kind: "receipt";
    id: string;
    at: number;
    action: GitIndexAction;
    count: number;
    lines: boolean;
    status: PublicationStatus;
  };

/** Refresh token for the visible state. It cannot authorize a write. */
export interface GitSnapshot {
  scope: string;
  version: string;
  head: GitHead;
  changes: GitChange[];
  /** Changes inside submodules were not checked. Gitlink changes still appear. */
  submodulesUnchecked: boolean;
  /** A folder selection never includes checkout-wide information. */
  repository: GitRepository | null;
}

/** Facts about a checkout, never permission to run hooks, sign or commit. */
export interface GitCommitRequirements {
  hooks: boolean;
  signing: boolean;
}

export interface GitRepository {
  /** HEAD, refs, creation point and shallow boundary. Editing or staging a file preserves it. */
  graphVersion: string;
  /** Only present for the managed branch in the checkout that recorded it. */
  creation?: GitBranchCreation;
  upstream: GitName | null;
  ahead: number | null;
  behind: number | null;
  refs: GitReference[];
  operation: GitOperation;
  /** Matches the last recorded stop. Does not establish who started the operation. */
  stopMatch?: "start" | "step";
  /** Resolutions evidenced by the index for this operation. A path can match HEAD and have no status row. */
  resolved: GitName[];
}

export interface GitBranchCreation {
  /** The pinned commit, independent of later movement of the base branch. */
  oid: string;
  /** Full local name of the base branch when available. */
  branch: GitName | null;
}

export type GitHistoryBase =
  | { kind: "ref"; name: GitName; oid: string }
  | { kind: "commit"; oid: string };

export interface GitBranchTarget {
  /** Current HEAD commit ID from the same checkout snapshot as the base. */
  head: string;
  base: GitHistoryBase;
}

export type GitMergeBase = { kind: "unique"; oid: string } | { kind: "none" } | { kind: "multiple" };

export interface GitBranchSummary {
  scope: string;
  version: string;
  target: GitBranchTarget;
  /** Commits in base..head, including merges. */
  headOnly: number;
  /** Commits in head..base. */
  baseOnly: number;
  mergeBase: GitMergeBase;
  /** Counts and common ancestors are limited to locally available history. */
  shallow: boolean;
}

export interface GitReference {
  name: GitName;
  /** Direct object ID, including the tag object for annotated tags. */
  oid: string;
  /** Target for commit navigation. Null when a tag has no known local commit. */
  commit: string | null;
  /** Unix seconds from the tagger or, for lightweight tags, the target commit's committer. */
  tagDate?: number;
  symbolic: GitName | null;
  upstream: GitName | null;
}

/** A full refs/tags/ name and its direct object ID from the same snapshot. */
export interface GitTagRef {
  name: GitName;
  oid: string;
}

export type GitTagFrom = { kind: "auto" } | { kind: "start" } | { kind: "tag"; tag: GitTagRef };

export interface GitTagRange {
  to: GitTagRef;
  /** Null includes the full history reachable from to. */
  from: GitTagRef | null;
}

export type GitSearch =
  /** Literal author, email or message match, also a commit ID prefix from four hex digits. */
  | { kind: "text"; text: string }
  | { kind: "message"; text: string }
  | { kind: "author"; text: string }
  | { kind: "sha"; text: string }
  /** Full commit ID from GitReference.commit or HEAD in the current snapshot. */
  | { kind: "tip"; oid: string }
  /** Walk to excluding from. Auto selects the nearest tagged strict ancestor. */
  | { kind: "tagRange"; to: GitTagRef; from: GitTagFrom }
  /** Walk base..head. A non-null filter applies the text query within that range. */
  | { kind: "branchRange"; target: GitBranchTarget; filter: string | null }
  /** Follow the first-parent history of a direct branch ref from the current snapshot. */
  | {
      kind: "branchSolo"; name: GitName; oid: string;
      /** On a new request, confirm an issued page end and return a fresh continuation without rows. */
      after?: string;
    }
  | { kind: "path"; path: GitName }
  | { kind: "clear" };

export interface GitGraphPage {
  scope: string;
  version: string;
  rows: GitGraphRow[];
  /** Confirmed endpoints on the first page of a tag range, even when empty. */
  tagRange?: GitTagRange;
  /** Single-use continuation. Only null marks the end of history. */
  next: string | null;
}

/** Lane state before the first row of a recorded graph page. */
export interface GitLaneFrontier {
  waiting: [string, number][];
  holes: number[];
  columns: number;
  occupied: (number | null)[];
}

export interface GitGraphRecord {
  start: number;
  lanes: GitLaneFrontier | null;
}

export type GitGraphSource = "history" | "search";

export interface GitGraphWindowPage {
  scope: string;
  version: string;
  start: number;
  lanes: GitLaneFrontier | null;
  rows: GitGraphRow[];
}

export interface GitGraphRow {
  oid: string;
  /** Full object IDs in commit order, including all merge parents. */
  parents: string[];
  author: string;
  /** Author time in Unix seconds. */
  timestamp: number;
  subject: string;
  authorTruncated: boolean;
  subjectTruncated: boolean;
}

export interface GitTreeDirectory {
  /** Full commit ID or annotated tag ID resolving to a commit. */
  commit: string;
  /** Literal path from the checkout root. Use "" for the root itself. */
  path: GitName;
}

export type GitTreeKind = "blob" | "tree" | "commit";

export interface GitTreeEntry {
  /** Full path, preserving bytes even if the display labels coincide. */
  path: GitName;
  mode: number;
  kind: GitTreeKind;
  oid: string;
  size: number | null;
}

export interface GitTreePage {
  scope: string;
  version: string;
  /** Resolved commit and directory object IDs. */
  commit: string;
  tree: string;
  entries: GitTreeEntry[];
  next: string | null;
}

export type GitRangeChoice =
  | { kind: "direct"; left: string; right: string }
  | { kind: "mergeBase"; left: string; right: string }
  | { kind: "branch"; left: string; right: string; base: GitHistoryBase }
  | { kind: "working"; left: string; version: string; untracked: boolean };

export interface GitCommitRange {
  commit: string;
  /** Full parent ID, or null for a root commit. */
  parent: string | null;
}

export type GitCommitKind = "added" | "deleted" | "modified" | "typeChanged" | "renamed" | "copied";

export interface GitCommitSide {
  path: GitName;
  mode: number;
  oid: string;
}

export interface GitCommitChange {
  /** Absolute index in this selection across all pages. */
  index: number;
  kind: GitCommitKind;
  score: number | null;
  before: GitCommitSide | null;
  after: GitCommitSide | null;
}

export interface GitCommitPage {
  scope: string;
  version: string;
  range: GitCommitRange;
  /** Opaque handle shared by all pages of this change list. */
  selection: string;
  changes: GitCommitChange[];
  next: string | null;
}

export interface GitReviewRoundPage extends GitCommitPage {
  /** The published presentation. Every page of this selection has the same snapshot. */
  snapshot: string;
}

/**
 * For an open round, missing means its recorded comparison is unavailable,
 * conflict means the round has advanced, and unavailable includes a replaced selection.
 */
export type GitReviewRoundResult<T> = { ok: true; value: T } | { ok: false; error: GitReviewFailure };

export type GitTraceMode = "history" | "blame";

export interface GitTracePage {
  scope: string;
  version: string;
  /** History in Git order, or the distinct source commits for this blame page. */
  rows: GitGraphRow[];
  /** For blame, one zero-based index into rows per line, in file order. */
  lines: number[];
  nextOffset: number | null;
  /** No continuation because the local history limit was reached. */
  limited?: boolean;
}

export interface GitFile {
  scope: string;
  version: string;
  file: GitFileVersion;
}

export interface GitChange {
  path: GitName;
  /** Porcelain v2 X and Y codes. Untracked paths have a separate kind. */
  staged: string;
  unstaged: string;
  detail: GitDetail;
}

export type GitConflictBlock =
  | { kind: "common"; text: string }
  | { kind: "conflict"; base: string; ours: string; theirs: string };

export interface GitConflictFile {
  scope: string;
  version: string;
  index: number;
  token: string;
  /** Exact working text, including manual edits. Blocks describe the three index stages. */
  working: string;
  blocks: GitConflictBlock[];
}

export type GitConflictSide = "base" | "ours" | "theirs" | "working";
export type GitLocalView =
  | { kind: "staged" }
  | { kind: "working" }
  | { kind: "conflict"; before: GitConflictSide; after: GitConflictSide };

export type GitContent =
  | { kind: "text"; text: string }
  | { kind: "binary"; size: number }
  | { kind: "tooLarge"; size: number }
  | { kind: "symlink" }
  | { kind: "gitlink" };

export interface GitFileVersion {
  path: GitName;
  mode: number | null;
  oid: string | null;
  content: GitContent;
}

/** Zero-based line ranges without context. Line endings are significant. */
export interface GitLineEdit {
  before: number;
  removed: number;
  after: number;
  added: number;
}

/** A missing side is null. An empty file has text of length zero. */
export interface GitComparison {
  scope: string;
  version: string;
  before: GitFileVersion | null;
  after: GitFileVersion | null;
  /** Null for non-text content, over 50,000 lines total, over 4,096 edits or exhausted alignment budget. */
  edits: GitLineEdit[] | null;
}

export interface GitStage { mode: number; oid: string }
export interface GitMovement { from: GitName; code: string; score: number }

export type GitDetail =
  | { kind: "untracked" }
  | { kind: "tracked"; head: GitStage; index: GitStage; sub: string; worktreeMode: number; movement: GitMovement | null }
  | { kind: "unmerged"; base: GitStage; ours: GitStage; theirs: GitStage; sub: string; worktreeMode: number };

export type GitRebaseBackend = "merge" | "apply";
export type GitOperation =
  | { kind: "none" }
  | { kind: "rewrite"; status: GitRewriteStatus }
  | { kind: "merge"; heads: string[] }
  | { kind: "rebase"; backend: GitRebaseBackend; onto: string | null; step: number; total: number; head: string | null }
  | { kind: "am"; step: number; total: number }
  | { kind: "cherryPick"; head: string | null; sequenced: boolean }
  | { kind: "revert"; head: string | null; sequenced: boolean }
  | { kind: "incomplete" }
  | { kind: "ambiguous" };

export type GitIndexAction = "stage" | "unstage";
export interface GitIndexChange {
  path: GitName;
  before: GitStage | null;
  after: GitStage | null;
}
/** Offsets within one side of an edit, zero-based and end-exclusive. */
export interface GitLineRange {
  edit: number;
  side: "before" | "after";
  start: number;
  end: number;
}

export type GitIndexSelection =
  | { kind: "files"; indices: readonly number[] }
  | { kind: "lines"; index: number; comparison: GitComparison; ranges: readonly GitLineRange[] };

export type GitIndexResult = "applied" | "cancelled" | "unknown";

export interface GitAmend {
  replaced: string;
  parents: string[];
  /** A local remote-tracking ref contains this commit. Absence is inconclusive. */
  published: boolean;
}

export type GitDirection = "fetch" | "push";
export type GitAccess = "anonymous" | "systemCredentials" | "sshAgent";

export type GitSyncStrategy = "ffOnly" | "merge" | "rebase";
export type GitSyncReason = "chooseRemote" | "chooseAccess" | "differentAddress" | "differentBranch" | "publish";

export interface GitSyncAccess {
  remote: string;
  address: string;
  direction: GitDirection;
  access: GitAccess;
}

export interface GitSyncPreferences {
  remote: string | null;
  pull: GitSyncStrategy;
  /** Up to 64 exact remote, address and direction matches. */
  access: GitSyncAccess[];
}

export interface GitSyncOption {
  intentId: string;
  remote: string;
  address: string;
  access: GitAccess;
  reference: string | null;
  primary: boolean;
  reason: GitSyncReason | null;
}

export interface GitSyncOptions {
  scope: string;
  version: string;
  fetch: GitSyncOption[];
  pull: GitSyncOption[];
  push: GitSyncOption[];
  /** One explicit action for the complete, locally verified set of sources. */
  fetchAll: string | null;
}

export interface GitSyncResult {
  outcome: GitConflictOutcome;
  updated: number;
  fetched: string[];
  failure: GitFailure | null;
}

export interface GitPendingPush {
  id: string;
  at: number;
  reference: string;
  before: string | null;
  after: string | null;
  remote: string | null;
}

export interface GitPushCheck {
  scope: string;
  version: string;
  id: string;
  observation: "before" | "after" | "diverged" | "unadvertised";
  observed: string | null;
}

export type GitContactPurpose = "submodule" | "check" | "fetch" | "prune"
  | { pull: { reference: string } }
  | { publishBranch: { branch: string; oid: string; reference: string; force?: { token: string; expected: string } } }
  | { publishTag: { name: string; oid: string } }
  | { reconcilePush: { id: string } }
  | { deleteBranch: { reference: string; oid: string } }
  | { deleteTag: { name: string; oid: string } };

export interface GitPushPlan {
  history?: {
    branch: string;
    mode: "normal" | "diverged" | "force";
    outgoing: { oid: string; subject: string }[];
    lost: { oid: string; subject: string }[];
    outgoingTotal: number;
    lostTotal: number;
  };
  scope: string;
  version: string;
  token: string;
  name: string;
  reference: string;
  before: string | null;
  after: string | null;
}

export interface GitTrackingChange {
  reference: string;
  old: string | null;
  new: string | null;
}

export interface GitFetchPlan {
  scope: string;
  version: string;
  token: string;
  name: string;
  heads: number;
  /** Requested refs/heads/* tip observed during Pull, absent if not advertised. */
  tip?: string;
  prune: boolean;
  changes: GitTrackingChange[];
}

export interface GitContact {
  purpose: GitContactPurpose;
  scope: string;
  version: string;
  token: string;
  name: string;
  direction: GitDirection;
  access: GitAccess;
  address: string;
}

export interface GitAdvertisement {
  scope: string;
  version: string;
  branches: number;
  tags: number;
}

export interface GitCommitPlan {
  scope: string;
  token: string;
  version: string;
  tree: string;
  amend: GitAmend | null;
  fingerprint: string | null;
}

export type GitCommitResult = { kind: "committed"; oid: string } | { kind: "unknown" };

export type GitNotice = "changed" | "lost" | "projectFolders";
export type GitFailure = "unavailable" | "revoked" | "changed" | "notCheckout" | "headUnavailable"
  | "worktreeMain" | "worktreeLocked" | "worktreeDestination" | "worktreeExists" | "worktreeUnsupported"
  | "worktreePathUnresolved" | "worktreeArchived"
  | "remoteInvalid" | "remoteUrl" | "remoteExists" | "remoteUnsupported" | "remotePruneHead"
  | "remoteAlreadyCurrent" | "remoteMissing" | "remoteMismatch" | "pushHooks" | "pushSigning" | "pushDiverged" | "pushRejected" | "pushNeedsFetch"
  | "remoteCredentials" | "remoteCancelled" | "remoteTooLarge" | "remoteTimeout" | "remoteFailed" | "pullDiverged" | "pullPublished"
  | "cloneEntryLimit" | "clonePathLimit" | "cloneListingLimit"
  | "tagInvalid" | "tagMessage" | "tagExists" | "tagUnsupported" | "tagIdentity" | "tagSigning"
  | "branchInvalid" | "branchExists" | "branchActive" | "branchUnmerged" | "branchOccupied" | "branchReserved"
  | "traceTooLarge" | "traceUnsupported"
  | "rangeNoBase" | "rangeMultipleBases" | "rangeUnsupported" | "rangeTooLarge" | "patchDestination" | "recoveryDestination" | "recoveryIncomplete"
  | "busy" | "stale" | "indexTooLarge" | "indexUnsupported" | "indexJournal" | "resetStorageFull"
  | "commitMessage" | "commitUnsupported" | "commitIdentity" | "commitSigning" | "commitCancelled"
  | "resolutionUnsupported" | "resolutionTooLarge" | "operationDirty" | "operationUnresolved" | "operationUnsupported" | "externalFilter";
export type GitResult<T> = { ok: true; value: T } | { ok: false; error: GitFailure };

/** Bound to one checked directory without a repository. A setup click is
 * single-use. Reopen to inspect the outcome before another attempt. */
export interface GitSetupAccess {
  readonly cwd: string;
  /** Can only list or choose a registered project worktree. */
  readonly projectScope?: string;
  run(request: { kind: "init" } | { kind: "clone"; url: string }, click: MouseEvent, signal: AbortSignal):
    Promise<GitResult<GitConflictOutcome>>;
  close(): void;
}

/** Available to the shipped Git plugin after activation. Each started discovery
 * supersedes the last selection, including when discovery fails. Omit the
 * team for the workspace folder. A missing team never selects its parent. */
export interface GitOperations {
  /** Use the exact comparison returned by this activation. Only list and reviews can start without a snapshot. */
  review(file: GitComparison, snapshot: string | null, action: GitReviewAction): Promise<GitReviewAnswer>;
  /** Read public assignments or revoke one observed epoch on the selected checkout. */
  reviewAccess(scope: string, action: GitReviewAccessAction): Promise<GitReviewAccessAnswer>;
  /** Review the selected branch comparison without opening any changed file. */
  reviewBranch?(scope: string, version: string, selection: string, snapshot: string | null, action: GitReviewAction): Promise<GitReviewAnswer>;
  /** Read the published current round in this checkout, using the host's recorded comparison.
   * version correlates the response with the page. It does not choose the commits. */
  openReviewRound?(scope: string, version: string, current: ReviewRound, cursor?: string, signal?: AbortSignal):
    Promise<GitReviewRoundResult<GitReviewRoundPage>>;
  /** Compare a changed file by its index within the latest recorded-round selection. */
  compareReviewRound?(scope: string, version: string, selection: string, index: number, signal: AbortSignal):
    Promise<GitReviewRoundResult<GitComparison>>;
  /** Read public thread history or decide on a thread at this recorded snapshot. */
  reviewRound?(scope: string, version: string, selection: string, snapshot: string, action: GitReviewRoundAction):
    Promise<GitReviewAnswer>;
  /** Private editor recovery for this live checkout, available in newer hosts. */
  reviewInputs?(scope: string, action: GitReviewInputAction): Promise<GitReviewInputAnswer>;
  /** Abort pending discovery to release its selection before a scope is
   * available. An already aborted signal leaves the current selection intact.
   * After success, release the scope with close(scope). */
  discover(workspace: WorkspaceRef, teamId?: string, signal?: AbortSignal): Promise<GitResult<GitScope> & { setup?: GitSetupAccess }>;
  /** The project folder a view's `places` entry names, to open as the person's
   * own choice. Null once it is detached, even if it is attached again. Nothing
   * is read before reopen, and each reopen supersedes the last selection. */
  folder?(workspace: WorkspaceRef, place: string): NonNullable<GitOpenedWorktree["worktree"]> | null;
  snapshot(scope: string): Promise<GitResult<GitSnapshot>>;
  /** Check the selected checkout without invoking hooks or a signing program.
   * Recheck at write time. An unsuccessful read leaves the requirements unknown. */
  commitRequirements(scope: string): Promise<GitResult<GitCommitRequirements>>;
  /** Publish the staged tree of the current checkout from a native Commit click.
   * The host supplies a receipt ID on dispatch, even if the reply is lost.
   * Refresh and inspect history on an unknown result. Never retry automatically. */
  commit(scope: string, version: string, message: string, click: MouseEvent):
    Promise<GitResult<GitCommitResult> & { receiptId?: string }>;
  /** Resolve the destination locally. Only a separate confirmation may contact it. */
  planContact(scope: string, version: string, name: string, direction: GitDirection, access: GitAccess, purpose: GitContactPurpose):
    Promise<GitResult<GitContact>>;
  /** Contact once. A download stays isolated until startPlan confirms its separate token. */
  inspectContact(scope: string, token: string, click: MouseEvent): Promise<GitResult<GitAdvertisement | GitFetchPlan | GitPushPlan | GitPushCheck | GitSubmodulePlan>>;
  /** Dismiss one unresolved local reminder without contacting the remote. */
  acknowledgePush(scope: string, id: string, click: MouseEvent): Promise<GitResult<void>>;
  /** Withdraw consent and request a stop. The worker may still be cleaning up
   * after this resolves or inspection returns remoteCancelled. If delivery fails,
   * retry cancellation with the same token while the checkout is still open. */
  cancelContact(scope: string, token: string): Promise<void>;
  /** Read local targets at snapshot.version. Supersedes only earlier sync options. */
  syncOptions(scope: string, version: string, preferences: GitSyncPreferences): Promise<GitResult<GitSyncOptions>>;
  /** Use the original click on a button carrying data-git-sync (intentId)
   * and data-git-sync-kind (fetch, pull, push or fetchAll). Set
   * data-git-sync-access to the offered access for a single destination.
   * Omit that attribute for fetchAll. Never replay a lost response. */
  startSync(scope: string, version: string, intentId: string, click: MouseEvent):
    Promise<GitResult<GitSyncResult> & { receiptId?: string }>;
  /** Withdraw the active intent. Its startSync result determines the outcome. */
  cancelSync(scope: string, intentId: string): Promise<void>;
  /** Prepare an amend or SSH-signed commit. The agent is contacted only on confirmation. */
  planCommit(scope: string, version: string, message: string, amend: boolean, publicKey: string | null):
    Promise<GitResult<GitCommitPlan>>;
  publishCommit(scope: string, token: string, click: MouseEvent):
    Promise<GitResult<GitCommitResult> & { receiptId?: string }>;
  /** Request cancellation before publication. Await publishCommit for the actual outcome. */
  cancelCommit(scope: string, token: string): Promise<void>;
  /** Start at the latest snapshot's repository.graphVersion. Omit next to
   * restart. On stale, refresh the snapshot and start a new walk. */
  graph(scope: string, version: string, next?: string, record?: GitGraphRecord): Promise<GitResult<GitGraphPage>>;
  /** Read an already delivered page in the active walk without consuming next.
   * Null means the page was not recorded or could not be retained. */
  graphWindow?(scope: string, version: string, source: GitGraphSource, index: number):
    Promise<GitResult<GitGraphWindowPage | null>>;
  /** Read divergence at repository.graphVersion. Only replaces the previous summary. */
  branchSummary(scope: string, version: string, target: GitBranchTarget): Promise<GitResult<GitBranchSummary>>;
  /** Search independently of graph at repository.graphVersion. Repeat the
   * query with next. Starting a new query or clear replaces the last search. */
  search(scope: string, version: string, query: GitSearch, next?: string, record?: GitGraphRecord):
    Promise<GitResult<GitGraphPage>>;
  /** Present when search accepts branchSolo. */
  readonly supportsBranchSolo?: true;
  /** One directory at repository.graphVersion. Pass the same directory
   * with its single-use continuation. A new directory leaves graph intact. */
  tree(scope: string, version: string, directory: GitTreeDirectory, next?: string): Promise<GitResult<GitTreePage>>;
  /** List changes at repository.graphVersion. Omit next to replace the current list. */
  changes(scope: string, version: string, range: GitCommitRange, next?: string): Promise<GitResult<GitCommitPage>>;
  /** Shares the changes cursor. In these pages range.parent is the actual base,
   * range.commit the target commit or private working tree ID. */
  range(scope: string, version: string, choice: GitRangeChoice, next?: string): Promise<GitResult<GitCommitPage>>;
  /** Export the complete selection to a new file via the host's Save dialog. */
  exportPatch(scope: string, version: string, selection: string, click: MouseEvent): Promise<GitResult<"saved" | "cancelled">>;
  /** Supply the list's selection and the change's original index. */
  compareCommit(scope: string, version: string, selection: string, index: number, signal?: AbortSignal): Promise<GitResult<GitComparison>>;
  /** Read the literal checkout-relative path at a commit. File reads and
   * commit comparisons supersede each other at the same graph version. */
  file(scope: string, version: string, commit: string, path: GitName): Promise<GitResult<GitFile>>;
  /** At graphVersion, follow renames or attribute committed lines. Shares
   * the file attempt. Start at offset zero and continue with nextOffset. */
  fileTrace(scope: string, version: string, commit: string, path: GitName, mode: GitTraceMode, offset: number):
    Promise<GitResult<GitTracePage>>;
  /** Consume a native confirmation click for this exact choice or operation.
   * Pass the latest file token when resolving from a text editor. Refresh
   * after every attempt. A conflict result means Git reached another stop. */
  applyConflict(scope: string, version: string, action: GitConflictAction, token: string | null, click: MouseEvent):
    Promise<GitResult<GitConflictOutcome> & { receiptId?: string }>;
  /** Preview a full commit ID, optionally pinned to a branch reference. */
  planIntegration(scope: string, version: string, kind: GitIntegrationKind, target: string, reference: string | null,
    rewrite?: GitRewriteRequest, mainline?: string):
    Promise<GitResult<GitIntegrationPlan>>;
  tag(scope: string, version: string, name: string): Promise<GitResult<GitTag>>;
  planTag(scope: string, version: string, action: GitTagAction): Promise<GitResult<GitTagPlan>>;
  /** A point identifies saved data. Only a fresh preview can authorize its restoration. */
  discardPoints(scope: string, version: string): Promise<GitResult<GitDiscardPoint[]>>;
  planDiscard(scope: string, version: string, action: GitDiscardAction): Promise<GitResult<GitDiscardPlan>>;
  /** Only the native picker chooses a destination. Returns the new folder name, or null on cancellation. */
  exportRecovery(scope: string, version: string, kind: GitRecoveryKind, id: string, click: MouseEvent): Promise<GitResult<string | null>>;
  resetPoints(scope: string, version: string): Promise<GitResult<GitResetPoint[]>>;
  planReset(scope: string, version: string, action: GitResetAction): Promise<GitResult<GitResetPlan>>;
  submodules(scope: string, version: string): Promise<GitResult<GitSubmodule[]>>;
  planSubmodule(scope: string, version: string, selection: GitSubmoduleSelection): Promise<GitResult<GitSubmodulePlan | GitContact>>;
  stashes(scope: string, version: string): Promise<GitResult<GitStashEntry[]>>;
  /** Save uses exact snapshot rows, including only explicitly selected untracked files. */
  planStash(scope: string, version: string, action: GitStashAction): Promise<GitResult<GitStashPlan>>;
  /** Recent local movements, newest first. Null selects this working directory's HEAD.
   * A new read supersedes any pending reflog read in this scope, even for another source. */
  reflog(scope: string, reference: string | null): Promise<GitResult<GitReflog>>;
  /** For restore, supply one complete OID from the local reflog and its source reference.
   * Only a unique occupied worktree can supply an ID to match against worktrees(). */
  planBranch(scope: string, version: string, action: GitBranchAction, target: string, reference: string | null):
    Promise<GitResult<GitBranchPlan> | { ok: false; error: "branchOccupied"; occupied: string | null }>;
  /** Read configured names even before the first fetch. Local only. */
  remotes(scope: string): Promise<GitResult<GitRemote[]>>;
  worktrees(scope: string): Promise<GitResult<GitWorktree[]>>;
  /** Read registered checkouts of the current project. Open IDs only select a checkout.
   * A verified source for the active repository has current: true and an empty worktrees list.
   * Use worktrees() for the active repository's registrations. */
  projectWorktrees?(scope: string): Promise<GitResult<GitProjectWorktrees>>;
  /** Click a data-git-parent button. Only one new child of this folder may be planned. */
  pickWorktreeParent(scope: string, click: MouseEvent): Promise<GitResult<string | null>>;
  /** Click a data-git-open button bearing a local worktree ID or a project open ID.
   * After replacing the old scope, gives the new selection (possibly a restored
   * checkout on refusal), or null if no scope survived. */
  openWorktree(scope: string, id: string, click: MouseEvent, signal?: AbortSignal):
    Promise<GitResult<void> & { selection?: GitOpenedWorktree | null }>;
  planWorktree(scope: string, version: string, action: GitWorktreeAction): Promise<GitResult<GitWorktreePlan>>;
  /** Check affected tracking refs and local branches. Never contacts a server. */
  planRemote(scope: string, version: string, action: GitRemoteAction): Promise<GitResult<GitRemotePlan>>;
  /** Start the latest preview for this scope once. Never retry a lost response. */
  startPlan(scope: string, token: string, click: MouseEvent):
    Promise<GitResult<GitConflictOutcome> & { receiptId?: string }>;
  /** Read an unmerged text file at the checkout root. Replaces the previous save token. */
  conflict(scope: string, version: string, index: number): Promise<GitResult<GitConflictFile>>;
  /** Consume the latest token and a native Save click. Only the working file changes.
   * Check the file after an uncertain result. Never replay a save. */
  saveResolution(scope: string, version: string, index: number, token: string, text: string, click: MouseEvent):
    Promise<GitResult<"saved" | "unknown">>;
  /** Use snapshot.version and the original index in snapshot.changes,
   * including for a folder. A new comparison supersedes the pending one. */
  compareLocal(scope: string, version: string, index: number, view: GitLocalView, signal?: AbortSignal): Promise<GitResult<GitComparison>>;
  /** Call synchronously from the named button's native click. The host
   * consumes the gesture once. Abort only before publishing starts.
   * Indices belong to snapshot.changes, including rows outside the viewport.
   * For lines pass the original result of the latest compareLocal call.
   * publishing reports the proposed index entries, including partial edits.
   * Use them only after an "applied" result. Older hosts omit the entries. */
  changeIndex(scope: string, version: string, action: GitIndexAction, selection: GitIndexSelection,
    click: MouseEvent, signal: AbortSignal, publishing: (receiptId: string, changes?: readonly GitIndexChange[]) => void): Promise<GitResult<GitIndexResult>>;
  /** A single pending wait per selection. On "lost", rediscover or refresh manually. */
  waitForChange(scope: string): Promise<GitResult<GitNotice>>;
  /** End observation and discard pending replies for this selection. */
  close(scope: string): void;
}
