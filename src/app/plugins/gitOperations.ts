import type {
  GitAccess, GitSyncOptions, GitSyncResult,
  GitBranchSummary, GitLocalView, GitTracePage, GitWorktreePlan, GitContact, GitCommitPlan, GitCommitResult,
  GitIndexAction, GitCommitPage, GitComparison, GitFile, GitGraphPage, GitTreePage, GitNotice, GitOperations, GitSetupAccess, GitResult,
  GitSubmodulePlan, GitDiscardPlan, GitRecoveryKind, GitResetPlan, GitStashPlan, GitTagPlan, GitRemotePlan, GitBranchPlan, GitIntegrationPlan, GitConflictOutcome, GitConflictAction, GitConflictFile, GitOpenedWorktree, GitProjectWorktrees, GitScope, GitSnapshot, GitWorktree, WorkspaceRef,
} from "@keepdeck/plugin-api";
import type { GitFailure } from "../../ipc/generated/gitOperations/GitFailure";
import type { GitBranchRefusal } from "../../ipc/generated/gitOperations/GitBranchRefusal";
import type { GitIndexSelection as WireSelection } from "../../ipc/generated/gitOperations/GitIndexSelection";
import type { GitGraphRequest } from "../../ipc/generated/gitOperations/GitGraphRequest";
import type { GitTarget } from "../../ipc/generated/gitOperations/GitTarget";
import type { GitProjectRepository } from "../../ipc/generated/gitOperations/GitProjectRepository";
import type { ReviewSelection, ReviewSource } from "../../ipc/gitReview";
import { gitOperations } from "../../ipc/gitOperations";
import type { DeckStore } from "../deckStore";
import { placeOf } from "../pluginSnapshots";

type Roots = DeckStore["workspaceRoots"];
export interface GitRootPublication {
  requested(): number;
  taken(): number | null;
  failed(): boolean;
  subscribe(listener: () => void): () => void;
}
type Page = GitGraphPage | GitTreePage | GitCommitPage;
type PageStream = "history" | "search" | "tree" | "changes";
type Attempt = {
  attempt: number;
  next?: string;
  restoring?: boolean;
  rows?: { selection: string; count: number; source: ReviewSource };
  planToken?: string;
  planKind?: "operation" | "commit" | "contact" | "diverged";
  inspecting?: string;
  resolution?: { index: number; token: string };
};
type Source =
  | { stream: PageStream; next: string | undefined; origin?: ReviewSource }
  | { stream: "branchSummary" }
  | { stream: "local"; index: number; view: GitLocalView; signal?: AbortSignal }
  | { stream: "conflict"; index: number }
  | { stream: "compareCommit"; selection: string; index: number; signal?: AbortSignal }
  | { stream: "file" }
  | { stream: "plan"; branch?: boolean };
type SyncGrant = { sync: string; kind: "fetch" | "pull" | "push" | "fetchAll"; access?: GitAccess };
type WorktreeChoice = { target: GitTarget; path: string; expectedFolderPath?: string };

// Keep a private copy. Mutating a returned option must never change which
// button, access mode or operation the host will accept.
function grants(options: GitSyncOptions) {
  const ids = new Map<string, SyncGrant>();
  for (const kind of ["fetch", "pull", "push"] as const) {
    for (const { intentId, access } of options[kind]) {
      if (!intentId || ids.has(intentId)) return;
      ids.set(intentId, { sync: intentId, kind, access });
    }
  }
  if (options.fetchAll) {
    if (ids.has(options.fetchAll)) return;
    ids.set(options.fetchAll, { sync: options.fetchAll, kind: "fetchAll" });
  }
  return ids;
}

type Selection = {
  target: GitTarget;
  /** When its directory came to where it is. Another stay ends it. */
  assignedAt: number | undefined;
  stopWaiting?: () => void;
  releaseReview?: () => void;
  reviewScope?: string;
  scope?: string;
  reading?: boolean;
  checkingCommit?: symbol;
  checkingRemotes?: symbol;
  sync?: { version: string; ids?: Map<string, SyncGrant> };
  syncing?: string;
  checkingSubmodules?: symbol;
  checkingResetPoints?: symbol;
  checkingDiscardPoints?: symbol;
  recoveryPoints?: Partial<Record<GitRecoveryKind, Set<string>>>;
  checkingStashes?: symbol;
  checkingTag?: symbol;
  checkingReflog?: symbol;
  checkingWorktrees?: symbol;
  checkingProjectWorktrees?: symbol;
  openingWorktree?: boolean;
  pickingParent?: boolean;
  parent?: string;
  worktrees?: Map<string, GitWorktree>;
  projectCatalog?: { scope: string; pending: Promise<GitResult<GitProjectWorktrees>> };
  projectRows?: Map<string, WorktreeChoice>;
  projectSource?: GitProjectRepository;
  worktree?: WorktreeChoice;
  checkout?: GitScope;
  vacant?: { scope: string; order: number };
  commitAttempt?: number;
  publishing?: string;
  conflictAttempt?: number;
  writing?: boolean;
  waiting?: boolean;
  failure?: GitFailure;
  graphVersion?: string | null;
  snapshot?: { version: string; count: number; rewrite?: string };
  history?: Attempt;
  branchSummary?: Attempt;
  search?: Attempt;
  tree?: Attempt;
  changes?: Attempt;
  file?: Attempt;
  local?: Attempt;
  conflict?: Attempt;
  plan?: Attempt;
  contactCancellation?: { attempt: number; token: string; request?: Promise<void> };
};

const maxResolutionBytes = 1_048_576;

// A real mouse or keyboard activation of a mounted button. The event path
// disappears after dispatch. Use the DOM method across adopted windows.
const consumed = new WeakSet<Event>();
function takeClick(click: MouseEvent, action: GitIndexAction | "commit" | "resolution" | GitConflictAction | SyncGrant | { token: string } | { open: string } | { recovery: string } | { patch: string } | { reminder: string } | { setup: string } | "worktreeParent") {
  if (!click?.isTrusted || click.type !== "click" || click.defaultPrevented || consumed.has(click)) return false;
  try {
    const path = Event.prototype.composedPath.call(click);
    const button = path.find((node): node is HTMLButtonElement =>
      "localName" in node && node.localName === "button" && "dataset" in node);
    if (!button?.isConnected || button.matches(":disabled") || button.closest("[inert], [aria-disabled=true]")) return false;
    if (typeof action === "object" && "sync" in action) {
      if (button.dataset.gitSync !== action.sync || button.dataset.gitSyncKind !== action.kind ||
          button.dataset.gitSyncAccess !== action.access) return false;
    } else if (typeof action === "object" && "setup" in action) {
      if (button.dataset.gitSetup !== action.setup) return false;
    } else if (typeof action === "object" && "token" in action) {
      if (button.dataset.gitPlan !== action.token) return false;
    } else if (typeof action === "object" && "open" in action) {
      if (!action.open || button.dataset.gitOpen !== action.open) return false;
    } else if (typeof action === "object" && "reminder" in action) {
      if (!action.reminder || button.dataset.gitReminder !== action.reminder) return false;
    } else if (typeof action === "object" && "recovery" in action) {
      if (button.dataset.gitRecovery !== action.recovery) return false;
    } else if (typeof action === "object" && "patch" in action) {
      if (!action.patch || button.dataset.gitExport !== action.patch) return false;
    } else if (typeof action === "object") {
      const expected = action.kind === "resolve" ? action.choice + "-" + action.index : action.kind;
      if (button.dataset.gitConflict !== expected) return false;
    } else switch (action) {
      case "worktreeParent": if (button.dataset.gitParent !== "") return false; break;
      case "resolution": if (button.dataset.gitResolution !== "") return false; break;
      case "commit": if (button.dataset.gitCommit !== "") return false; break;
      default: if (button.dataset.gitIndex !== action) return false;
    }
  } catch {
    return false;
  }
  consumed.add(click);
  return true;
}

function validIndex(index: number, count: number) {
  return Number.isInteger(index) && index >= 0 && index < count;
}

function failure(error: unknown): { ok: false; error: GitFailure } {
  switch (error) {
    case "revoked":
    case "changed":
    case "notCheckout":
    case "headUnavailable":
    case "busy":
    case "stale":
    case "indexTooLarge":
    case "resetStorageFull":
    case "indexJournal":
    case "commitIdentity":
    case "commitCancelled":
    case "commitSigning":
    case "commitUnsupported":
    case "commitMessage":
    case "resolutionUnsupported":
    case "resolutionTooLarge":
    case "rangeNoBase":
    case "rangeMultipleBases":
    case "rangeUnsupported":
    case "rangeTooLarge":
    case "traceTooLarge":
    case "traceUnsupported":
    case "recoveryDestination":
    case "recoveryIncomplete":
    case "patchDestination":
    case "worktreeMain":
    case "worktreeLocked":
    case "worktreeDestination":
    case "worktreeExists":
    case "worktreeUnsupported":
    case "worktreePathUnresolved":
    case "worktreeArchived":
    case "tagInvalid":
    case "tagMessage":
    case "tagExists":
    case "tagSigning":
    case "tagIdentity":
    case "tagUnsupported":
    case "remoteInvalid":
    case "remoteUrl":
    case "remoteExists":
    case "remoteUnsupported":
    case "remotePruneHead":
    case "remoteAlreadyCurrent":
    case "remoteMissing":
    case "remoteMismatch":
    case "pushHooks":
    case "pushSigning":
    case "pushNeedsFetch":
    case "pushDiverged":
    case "pushRejected":
    case "pullDiverged":
    case "pullPublished":
    case "remoteCredentials":
    case "remoteCancelled":
    case "remoteTooLarge":
    case "cloneEntryLimit":
    case "clonePathLimit":
    case "cloneListingLimit":
    case "remoteTimeout":
    case "remoteFailed":
    case "branchInvalid":
    case "branchExists":
    case "branchActive":
    case "branchUnmerged":
    case "branchOccupied":
    case "branchReserved":
    case "operationDirty":
    case "operationUnsupported":
    case "externalFilter":
    case "operationUnresolved":
    case "indexUnsupported":
    case "unavailable":
      return { ok: false, error: error satisfies GitFailure };
    default:
      return { ok: false, error: "unavailable" };
  }
}

/** Copy only the host's assignment stamps. */
function projectOf(roots: Roots, { id: workspace, instance }: WorkspaceRef): GitTarget | null {
  const root = roots().get(workspace);
  return root?.instance === instance ? { workspace, instance, assignedAt: root.assignedAt, team: null } : null;
}

/** A team must be attached at the time of selection, even if the workspace
 * itself is still open. Without a team the project is asked for, and it has
 * an answer only while it has a single folder. */
function targetOf(roots: Roots, ref: WorkspaceRef, teamId?: string): GitTarget | null {
  const project = projectOf(roots, ref);
  const root = roots().get(ref.id);
  if (!project || !root) return null;
  if (teamId === undefined) {
    const ids = Object.keys(root.folders);
    return ids.length === 1 ? { ...project, folderId: ids[0] } : null;
  }
  if (typeof teamId !== "string" || !Object.prototype.hasOwnProperty.call(root.teams, teamId)) return null;
  return { ...project, team: { id: teamId, assignedAt: root.teams[teamId].assignedAt } };
}

/** How a tree of the project is opened. A linked one is reached through the
 * folder its registration was read from. A main tree has no registration:
 * only the project folder attached at that very path opens it, whichever
 * folder of the same repository the list came through. */
function treeChoice(roots: Roots, project: GitTarget, sourceId: string, { path, registration }: Pick<GitWorktree, "path" | "registration">): WorktreeChoice | null {
  if (registration) return { path, target: { ...project, folderId: sourceId, linked: { path, registration } } };
  const folders = Object.entries(roots().get(project.workspace)?.folders ?? {});
  const own = folders.find(([, folder]) => folder.cwd === path);
  return own ? { path, expectedFolderPath: path, target: { ...project, folderId: own[0] } } : null;
}

/** The stay of the directory the target names: its team's, or the folder's. */
function directoryOf(roots: Roots, { workspace, instance, team, folderId }: GitTarget) {
  const root = roots().get(workspace);
  if (root?.instance !== instance) return undefined;
  return team ? root.teams[team.id] : folderId === undefined ? undefined : root.folders[folderId];
}

interface WorktreeDoors {
  // Host only. Never hand a plugin the activation key.
  onReviewScope?(scope: { owner: string; key: string; target: GitTarget; current(): boolean }): () => void;
  pickParent(): Promise<string | null>;
}

function directChild(parent: string | undefined, path: string) {
  if (!parent || !parent.startsWith("/") || typeof path !== "string") return false;
  const prefix = parent === "/" ? "/" : parent + "/";
  if (!path.startsWith(prefix)) return false;
  const name = path.slice(prefix.length);
  return !!name && name !== "." && name !== ".." && !name.includes("/") && !name.includes("\0") && name.trim() === name;
}

/** One queue per host. Only ownership changes are serialized. A slow
 * discovery must never hold up revocation or the next selection. */
export function createGitOperations(roots: Roots, ipc = gitOperations, publication?: GitRootPublication, doors?: WorktreeDoors) {
  let tail = Promise.resolve();
  let retiring: string | undefined;
  function enqueue<T>(job: () => Promise<T>): Promise<T> {
    const result = tail.then(job);
    tail = result.then(() => {}, () => {});
    return result;
  }

  // Retain a failed release for retry before allowing another bind.
  async function release() {
    if (retiring === undefined) return;
    await ipc.revoke(retiring);
    retiring = undefined;
  }

  return (active: () => boolean) => {
    let owner: string | undefined;
    let selected: Selection | undefined;
    // Rust can receive concurrent invocations out of order.
    let sequence = 0;
    // Do not retain file text after the plugin releases a comparison.
    const compared = new WeakMap<GitComparison, Attempt>();
    const reviews = new WeakMap<GitComparison, { selection: ReviewSelection; valid(): boolean }>();
    const attempts = { history: 0, branchSummary: 0, search: 0, tree: 0, changes: 0, file: 0, local: 0, conflict: 0, plan: 0, sync: 0, recorded: 0 };
    let revoked = false;

    function current(selection: Selection) {
      if (revoked || !active() || selected !== selection) return false;
      const { target, assignedAt } = selection;
      return roots().get(target.workspace)?.assignedAt === target.assignedAt
        && directoryOf(roots, target)?.assignedAt === assignedAt;
    }

    async function withReviewScope<T>(scope: string, run: (owner: string) => Promise<T>) {
      const selection = selected;
      const denied = { ok: false, error: "denied" } as const;
      if (!owner || !selection?.scope || scope !== selection.scope || selection.reviewScope !== scope || !current(selection)) {
        return denied;
      }
      const result = await run(owner);
      return current(selection) && selection.scope === scope ? result : denied;
    }

    function reviewAllowed({ target, worktree }: Selection) {
      return !worktree && target.linked === undefined;
    }

    function retireOwner() {
      // Read the key inside the queue so this also retires a pending bind.
      void enqueue(async () => {
        if (owner === undefined) return;
        retiring = owner;
        owner = undefined;
        sequence = 0;
        await release();
      });
    }

    function clearSelection() {
      const previous = selected;
      selected = undefined;
      previous?.stopWaiting?.();
      previous?.releaseReview?.();
    }

    function invalidate(selection: Selection, cause: GitFailure) {
      selection.failure = cause;
      clearSelection();
      retireOwner();
    }

    // The deck can restore an open view before the lifecycle has accepted
    // this page's roots. Sample once after connection (including a reload
    // that resumed numbering), so unrelated later updates cannot starve Git.
    function published(selection: Selection, source: GitRootPublication): Promise<boolean> {
      return new Promise(resolve => {
        let wanted: number | undefined;
        const unsubscribe = source.subscribe(check);
        function finish(ready: boolean) {
          unsubscribe();
          selection.stopWaiting = undefined;
          resolve(ready);
        }
        function check() {
          if (source.failed() || !current(selection)) return finish(false);
          const taken = source.taken();
          if (taken === null) return;
          wanted ??= source.requested();
          if (taken >= wanted) finish(true);
        }
        selection.stopWaiting = () => finish(false);
        check();
      });
    }

    async function query<T extends GitNotice | GitScope | GitSnapshot>(
      selection: Selection, execute: (key: string) => Promise<T>, keepFailed = false,
    ): Promise<GitResult<T>> {
      if (!current(selection)) return failure("revoked");
      try {
        // Even a bound owner may already be queued for retirement.
        const key = await enqueue(async () => {
          await release();
          if (!current(selection)) return undefined;
          owner ??= await ipc.bind();
          return owner;
        });
        if (!key || !current(selection)) return failure("revoked");
        const value = await execute(key);
        if (!current(selection)) return failure("revoked");
        if (typeof value === "object") {
          selection.scope = value.scope;
          if ("repository" in value) {
            if (value.version !== selection.snapshot?.version) {
              selection.sync = undefined;
              selection.checkingSubmodules = undefined;
              selection.recoveryPoints = undefined;
              selection.local = undefined;
              selection.conflict = undefined;
              selection.plan = undefined;
            }
            // Index evidence may change without a new status or graph version.
            // Retire both a pending request and a previously issued token.
            const operation = value.repository?.operation;
            const stop = operation?.kind === "rewrite" ? operation.status : undefined;
            const rewrite = stop?.kind === "paused"
              ? JSON.stringify([stop.id, stop.branch, stop.target, stop.group, stop.oid, stop.conflict, stop.blocked, stop.canAbort, stop.canContinue])
              : stop?.kind === "recoverable" ? stop.id : stop?.kind;
            if (rewrite !== selection.snapshot?.rewrite) selection.plan = undefined;
            selection.snapshot = { version: value.version, count: value.changes.length, rewrite };
            const version = value.repository?.graphVersion ?? null;
            if (version !== selection.graphVersion) {
              selection.sync = undefined;
              selection.plan = undefined;
              selection.history = undefined;
              selection.branchSummary = undefined;
              selection.search = undefined;
              selection.tree = undefined;
              selection.changes = undefined;
              selection.file = undefined;
            }
            selection.graphVersion = version;
          } else if (value.extent === "folder") selection.graphVersion = null;
        }
        return { ok: true, value };
      } catch (error) {
        // A failed snapshot can revoke a graph request before the snapshot
        // or wait arrives. Preserve the native cause for both pending reads.
        if (!current(selection)) {
          if (selection.failure === "revoked" && error === "unavailable") return failure(error);
          return failure(selection.failure ?? "revoked");
        }
        const result = failure(error);
        // Discovery reports a positively inspected, pinned non-Git directory.
        if (result.error === "notCheckout" && !selection.scope) return result;
        if (!keepFailed && result.error !== "busy") invalidate(selection, result.error);
        return result;
      }
    }

    // Keep each request single-flight through IPC delivery as well as native execution.
    async function read<T extends GitNotice | GitSnapshot>(
      scope: string,
      flag: "reading" | "waiting",
      action: (key: string, scope: string) => Promise<T>,
    ): Promise<GitResult<T>> {
      const selection = selected;
      if (!selection || typeof scope !== "string" || selection.scope !== scope) return failure("revoked");
      if (selection[flag]) return failure("busy");
      selection[flag] = true;
      try {
        return await query(selection, (key) => action(key, scope));
      } finally {
        selection[flag] = false;
      }
    }

    async function versioned<T extends Page | GitBranchSummary | GitComparison | GitFile | GitTracePage | GitConflictFile | GitIntegrationPlan | GitBranchPlan | GitSubmodulePlan | GitDiscardPlan | GitResetPlan | GitStashPlan | GitTagPlan | GitRemotePlan | GitWorktreePlan | GitCommitPlan | GitContact>(
      source: Source,
      scope: string,
      version: string,
      execute: (key: string, attempt: number) => Promise<T>,
    ): Promise<GitResult<T>> {
      const selection = selected;
      if (!owner || !selection || !current(selection) || typeof scope !== "string" || selection.scope !== scope) {
        return failure("revoked");
      }
      if (source.stream === "plan") {
        if (selection.graphVersion == null) return failure("notCheckout");
        if (selection.snapshot?.version !== version) return failure("stale");
      } else if (source.stream === "local" || source.stream === "conflict") {
        if (source.stream === "conflict" && selection.graphVersion === null) return failure("notCheckout");
        const { snapshot } = selection;
        if (!snapshot || snapshot.version !== version || !validIndex(source.index, snapshot.count)) return failure("stale");
      } else {
        if (selection.graphVersion === null) return failure("notCheckout");
        if (typeof version !== "string" || selection.graphVersion !== version) return failure("stale");
      }
      // Only a commit comparison depends on the active change list. A
      // continuation keeps its attempt, even while the next page is in flight.
      const list = source.stream === "compareCommit" ? selection.changes : undefined;
      if (source.stream === "compareCommit" && (!list?.rows || list.rows.selection !== source.selection
        || !validIndex(source.index, list.rows.count))) return failure("stale");
      const stream = source.stream === "compareCommit" ? "file" : source.stream;
      const signal = "signal" in source ? source.signal : undefined;
      if (signal?.aborted) return failure("stale");
      // A new request can overtake a reply in either direction across IPC,
      // even at the same version. Consume a continuation before sending.
      const next = "next" in source ? source.next : undefined;
      const pending: Attempt | undefined = next === undefined ? { attempt: ++attempts[stream] } : selection[stream];
      if (!pending || pending.next !== next) return failure("stale");
      if (pending.restoring) return failure("busy");
      pending.next = undefined;
      selection[stream] = pending;
      const latest = () => selection[stream] === pending && (!list || selection.changes === list);
      const key = owner;
      const cancel = () => {
        if (selection[stream] === pending) selection[stream] = undefined;
        void ipc.cancelComparison(key, scope, stream === "local", pending.attempt).catch(() => {});
      };
      signal?.addEventListener("abort", cancel, { once: true });
      try {
        const value = await execute(key, pending.attempt);
        if (!current(selection)) return failure("revoked");
        if (!latest() || value.scope !== scope || value.version !== version) return failure("stale");
        if (source.stream === "local" && "edits" in value) {
          compared.set(value, pending);
          if (source.view.kind !== "conflict" && selection.graphVersion != null && reviewAllowed(selection)) {
            reviews.set(value, {
              selection: { kind: "local", version, attempt: pending.attempt, index: source.index, view: source.view },
              valid: () => current(selection) && latest(),
            });
          }
        }
        if (source.stream === "compareCommit" && "edits" in value && list?.rows && reviewAllowed(selection)) {
          reviews.set(value, {
            selection: { ...list.rows.source, graph: version, index: source.index },
            valid: () => current(selection) && latest(),
          });
        }
        if (source.stream === "conflict") {
          if (!("index" in value) || !("token" in value) || value.index !== source.index || !value.token) return failure("stale");
          pending.resolution = { index: value.index, token: value.token };
        }
        if (source.stream === "plan") {
          if (!("token" in value) || !value.token) return failure("stale");
          pending.planKind = "amend" in value ? "commit" : "access" in value ? "contact" : "operation";
          // An ancestor is actionable only for an approved interactive
          // replay. Editable drafts have no matching grant in Rust.
          const actionable = !("relation" in value) ||
            (value.rewrite ? !value.rewrite.needsMessage : value.relation !== "current");
          const unchanged = "kind" in value && value.kind === "reset" && !value.changes;
          if (!unchanged && actionable && (!("conflicts" in value) || !value.conflicts.length)) pending.planToken = value.token;
        }
        if ("selection" in value) {
          if (pending.rows && pending.rows.selection !== value.selection) return failure("stale");
          const origin = pending.rows?.source ?? ("origin" in source ? source.origin : undefined);
          if (!origin) return failure("stale");
          pending.rows = { selection: value.selection, count: (pending.rows?.count ?? 0) + value.changes.length, source: origin };
        }
        if ("next" in value) pending.next = value.next ?? undefined;
        return { ok: true, value };
      } catch (error) {
        // An unavailable page or comparison permits retrying on the same scope.
        // A failed snapshot has already retired that scope.
        if (!current(selection)) return failure(selection.failure === "changed" ? "changed" : "revoked");
        if (!latest()) return failure("stale");
        // A failed continuation consumes its token. Earlier change rows
        // remain available until the list is replaced or the graph changes.
        if (!pending.rows) selection[stream] = undefined;
        if (source.stream === "plan" && source.branch && error && typeof error === "object" && "occupied" in error) {
          const refusal: GitBranchRefusal = { occupied: typeof error.occupied === "string" ? error.occupied : null };
          const result: Awaited<ReturnType<GitOperations["planBranch"]>> = {
            ok: false, error: "branchOccupied", occupied: refusal.occupied,
          };
          return result;
        }
        const result = failure(error);
        if (result.error === "revoked" || result.error === "changed") invalidate(selection, result.error);
        return result;
      } finally {
        signal?.removeEventListener("abort", cancel);
      }
    }

    function page<T extends Page>(
      stream: PageStream,
      scope: string,
      version: string,
      next: string | undefined,
      execute: (key: string, scope: string, request: GitGraphRequest) => Promise<T>,
      origin?: ReviewSource,
    ) {
      return versioned({ stream, next, origin }, scope, version,
        (key, attempt) => execute(key, scope, { attempt, version, next: next ?? null }));
    }

    async function runCommit(selection: Selection, run: (id: string) => Promise<GitCommitResult>):
      Promise<GitResult<GitCommitResult> & { receiptId: string }> {
      const receiptId = crypto.randomUUID();
      selection.writing = true;
      try {
        const value = await run(receiptId);
        return { ok: true, value, receiptId };
      } catch (error) {
        // A transport failure can follow an already published ref.
        const result = failure(error);
        if (result.error === "unavailable" && error !== "unavailable") {
          return { ok: true, value: { kind: "unknown" }, receiptId };
        }
        return { ...result, receiptId };
      } finally {
        selection.writing = false;
      }
    }

    async function runOperation<T extends GitConflictOutcome | GitSyncResult>(
      selection: Selection, receiptId: string, run: () => Promise<T>, uncertain: T,
    ): Promise<GitResult<T> & { receiptId: string }> {
      selection.writing = true;
      try {
        const value = await run();
        return { ok: true, value, receiptId };
      } catch (error) {
        const result = failure(error);
        if (result.error === "unavailable" && error !== "unavailable") {
          return { ok: true, value: uncertain, receiptId };
        }
        return { ...result, receiptId };
      } finally {
        selection.writing = false;
      }
    }

    async function inspect<T>(scope: string, field: "checkingCommit" | "checkingSubmodules" | "checkingResetPoints" | "checkingDiscardPoints" | "checkingStashes" | "checkingTag" | "checkingReflog" | "checkingRemotes" | "checkingWorktrees" | "checkingProjectWorktrees",
      read: (owner: string, scope: string) => Promise<T>): Promise<GitResult<T>> {
      const selection = selected;
      const project = field === "checkingProjectWorktrees";
      if (!owner || !selection || !current(selection) || typeof scope !== "string" ||
          (selection.scope !== scope && !(project && selection.vacant?.scope === scope))) {
        return failure("revoked");
      }
      if (selection.graphVersion === null && field !== "checkingSubmodules") return failure("notCheckout");
      // A reopened panel replaces its own native catalog request. Only
      // the new read may deliver a result or invalidate this selection.
      if (selection[field] && field !== "checkingReflog" && field !== "checkingStashes" &&
          field !== "checkingSubmodules" && field !== "checkingTag") return failure("busy");
      const request = Symbol();
      selection[field] = request;
      try {
        const value = await read(owner, scope);
        if (!current(selection)) return failure("revoked");
        if (selection[field] !== request) return failure("stale");
        return { ok: true, value };
      } catch (error) {
        if (!current(selection)) return failure("revoked");
        if (selection[field] !== request) return failure("stale");
        const result = failure(error);
        if (field !== "checkingProjectWorktrees" && (result.error === "revoked" || result.error === "changed")) {
          invalidate(selection, result.error);
        }
        return result;
      } finally {
        if (selection[field] === request) selection[field] = undefined;
      }
    }

    async function points<T extends { id: string }>(scope: string, version: string, kind: GitRecoveryKind,
      read: (owner: string, scope: string, version: string) => Promise<T[]>): Promise<GitResult<T[]>> {
      const selection = selected;
      if (!selection || !current(selection) || selection.scope !== scope) return failure("revoked");
      if (selection.snapshot?.version !== version) return failure("stale");
      const catalog: Partial<Record<GitRecoveryKind, Set<string>>> = selection.recoveryPoints ??= {};
      const result = await inspect(scope, kind === "reset" ? "checkingResetPoints" : "checkingDiscardPoints",
        (key, id) => read(key, id, version));
      if (result.ok) {
        if (selection.recoveryPoints !== catalog || !current(selection)) return failure("stale");
        catalog[kind] = new Set(result.value.map(point => point.id));
      }
      return result;
    }

    function setupAccess(selection: Selection, key: string, id: number, cwd: string): GitSetupAccess {
      let used = false;
      const projectScope = crypto.randomUUID();
      selection.vacant = { scope: projectScope, order: id };
      const close = () => {
        if (selected === selection) invalidate(selection, "revoked");
      };
      return {
        cwd, close, projectScope,
        async run(request, click, signal) {
          if (!current(selection) || owner !== key || used || selection.openingWorktree || signal.aborted) return failure("revoked");
          if (request.kind !== "init" && request.kind !== "clone") return failure("revoked");
          if (!takeClick(click, { setup: request.kind })) return failure("revoked");
          used = true;
          selection.writing = true;
          // A lost cancellation reply says nothing about installation.
          // Keep the original write's result even if discovery moved on.
          const cancel = () => { void ipc.cancelSetup(key, id).catch(() => {}); };
          signal.addEventListener("abort", cancel, { once: true });
          try {
            const value = await ipc.setup(key, id, request);
            return { ok: true, value };
          } catch (error) {
            return failure(error);
          } finally {
            signal.removeEventListener("abort", cancel);
            selection.writing = false;
            close();
          }
        },
      };
    }

    async function discoverSelection(selection: Selection, signal?: AbortSignal, keepFailed = false) {
      const cancel = () => {
        if (selected === selection) invalidate(selection, "revoked");
      };
      signal?.addEventListener("abort", cancel, { once: true });
      try {
        if (signal?.aborted) {
          cancel();
          return failure("revoked");
        }
        if (publication && !await published(selection, publication)) {
          const reason = current(selection) ? "unavailable" : "revoked";
          if (!keepFailed) cancel();
          return failure(reason);
        }
        const path = selection.worktree?.expectedFolderPath;
        return await query(selection, key => path === undefined
          ? ipc.discover(key, selection.target, ++sequence)
          : ipc.discover(key, selection.target, ++sequence, path), keepFailed);
      } finally {
        signal?.removeEventListener("abort", cancel);
      }
    }

    function acceptOpening(selection: Selection, scope: GitScope) {
      selection.checkout = scope;
      if (scope.extent === "checkout" && owner && reviewAllowed(selection)) {
        selection.reviewScope = scope.scope;
        selection.releaseReview = doors?.onReviewScope?.({
          owner, key: scope.scope, target: selection.target, current: () => current(selection),
        });
      }
    }

    function replace(target: GitTarget, worktree?: WorktreeChoice) {
      clearSelection();
      const selection: Selection = { target, assignedAt: directoryOf(roots, target)?.assignedAt, worktree };
      selected = selection;
      return selection;
    }

    async function reopen(selection: Selection, expected: GitScope, signal?: AbortSignal): Promise<GitResult<GitScope>> {
      const result = await discoverSelection(selection, signal, true);
      if (selected !== selection || signal?.aborted) return failure("revoked");
      if (!result.ok || !current(selection) || result.value.extent !== expected.extent || !expected.checkoutId ||
          result.value.checkoutId !== expected.checkoutId) {
        const cause = result.ok ? "changed" : result.error;
        invalidate(selection, cause);
        return failure(cause);
      }
      acceptOpening(selection, result.value);
      return result;
    }

    function opened(selection: Selection, scope: GitScope): GitOpenedWorktree {
      const choice = selection.worktree;
      return {
        scope,
        worktree: choice && {
          path: choice.path,
          reopen: async signal => {
            if (signal.aborted || revoked || !active()) return failure("revoked");
            return reopen(replace(choice.target, choice), scope, signal);
          },
        },
      };
    }

    async function projectWorktrees(scope: string): Promise<GitResult<GitProjectWorktrees>> {
      const selection = selected;
      if (!selection || !current(selection) || (selection.scope !== scope && selection.vacant?.scope !== scope)) {
        return failure("revoked");
      }
      if (selection.projectCatalog?.scope === scope) return selection.projectCatalog.pending;
      const pending = readProjectWorktrees(selection, scope).finally(() => {
        if (selection.projectCatalog?.pending === pending) selection.projectCatalog = undefined;
      });
      selection.projectCatalog = { scope, pending };
      return pending;
    }

    async function readProjectWorktrees(selection: Selection, scope: string): Promise<GitResult<GitProjectWorktrees>> {
      const vacant = selection.vacant;
      const result = await inspect(scope, "checkingProjectWorktrees", (key, selectedScope) =>
        vacant?.scope === scope ? ipc.projectWorktrees(key, "", vacant.order) : ipc.projectWorktrees(key, selectedScope));
      if (!result.ok) return result;
      if (!current(selection)) return failure("revoked");
      const rows = new Map<string, WorktreeChoice>();
      const project = { id: selection.target.workspace, instance: selection.target.instance };
      const base = projectOf(roots, project);
      if (!base) return failure("revoked");
      // A single folder is opened as the project itself, not as a row.
      const alone = targetOf(roots, project) !== null;
      const repositories = result.value.repositories.map(repository => ({
        ...repository,
        worktrees: repository.worktrees.map(tree => {
          const { folderId } = repository;
          if (folderId === null || !tree.available || (tree.workspace && alone) || tree.teams.length) return tree;
          const choice = treeChoice(roots, base, folderId, tree);
          if (!choice) return tree;
          const openId = crypto.randomUUID();
          rows.set(openId, choice);
          return { ...tree, openId };
        }),
      }));
      selection.projectRows = rows;
      selection.projectSource = result.value.repositories.find(repository => repository.current);
      return { ok: true as const, value: { ...result.value, repositories } };
    }

    async function worktreeChoice(selection: Selection, scope: string, id: string): Promise<GitResult<WorktreeChoice>> {
      const project = selection.projectRows?.get(id);
      if (project) return { ok: true, value: project };
      const row = selection.worktrees?.get(id);
      if (!row) return failure("stale");
      if (!selection.projectSource) {
        const catalog = await projectWorktrees(scope);
        if (!catalog.ok) return catalog;
      }
      const source = selection.projectSource;
      if (!source) return failure("unavailable");
      const { workspace, instance } = selection.target;
      if (source.folderId === null) return failure("unavailable");
      const currentPath = selection.worktree?.path ?? directoryOf(roots, selection.target)?.cwd;
      if (row.path === currentPath) return failure("stale");
      const base = projectOf(roots, { id: workspace, instance });
      if (!base) return failure("revoked");
      const choice = treeChoice(roots, base, source.folderId, row);
      return choice ? { ok: true, value: choice } : failure("stale");
    }

    /** Opens what the person looks at now. Without a target nothing is open. */
    async function openTarget(target: GitTarget | null, signal?: AbortSignal, folder?: WorktreeChoice):
      Promise<GitResult<GitScope> & { setup?: GitSetupAccess }> {
      if (revoked || !active() || signal?.aborted) return failure("revoked");
      if (!target) {
        clearSelection();
        retireOwner();
        return failure("revoked");
      }
      const selection = replace(target, folder);
      const result = await discoverSelection(selection, signal);
      if (signal?.aborted || (result.ok ? !current(selection) : result.error === "revoked")) {
        if (selected === selection) invalidate(selection, "revoked");
        return failure("revoked");
      }
      if (!result.ok && result.error === "notCheckout" && owner && current(selection)) {
        const cwd = directoryOf(roots, target)?.cwd;
        if (!cwd) {
          invalidate(selection, "revoked");
          return failure("revoked");
        }
        return { ...result, setup: setupAccess(selection, owner, sequence, cwd) };
      }
      if (result.ok) acceptOpening(selection, result.value);
      return result;
    }

    /** The folder a place names, while that attachment of it lasts. */
    function folderChoice(workspace: WorkspaceRef, id: string): WorktreeChoice | null {
      const place = placeOf(id);
      const project = projectOf(roots, workspace);
      if (!project || place?.at.kind !== "folder" || place.instance !== project.instance) return null;
      const target = { ...project, folderId: place.at.id };
      const stay = directoryOf(roots, target);
      return stay?.assignedAt === place.at.assignedAt ? { target, path: stay.cwd, expectedFolderPath: stay.cwd } : null;
    }

    let writeAttempt = 0;
    const service: GitOperations = {
      discover: (workspace, teamId, signal) => openTarget(targetOf(roots, workspace, teamId), signal),
      folder({ id, instance }, place) {
        const picked = revoked || !active() ? null : folderChoice({ id, instance }, place);
        return picked && {
          path: picked.path,
          reopen(signal) {
            const now = folderChoice({ id, instance }, place);
            return openTarget(now?.target ?? null, signal, now ?? undefined);
          },
        };
      },
      snapshot: (scope) => read(scope, "reading", ipc.snapshot),
      commitRequirements: scope => inspect(scope, "checkingCommit", ipc.commitRequirements),
      projectWorktrees,
      async worktrees(scope) {
        const selection = selected;
        const result = await inspect(scope, "checkingWorktrees", ipc.worktrees);
        if (!result.ok) return result;
        if (!selection || !current(selection)) return failure("revoked");
        // Keep the registration and ID separate from the plugin's mutable rows.
        selection.worktrees = new Map(result.value.filter(row => !row.bare && !row.prunable)
          .map(row => [row.id, { ...row }]));
        return result;
      },
      async openWorktree(scope, id, click, signal) {
        const selection = selected;
        if (!selection || !current(selection) || (selection.scope !== scope && selection.vacant?.scope !== scope) ||
            signal?.aborted || !takeClick(click, { open: id })) {
          return failure("revoked");
        }
        if (selection.openingWorktree || selection.writing) return failure("busy");
        selection.openingWorktree = true;
        try {
          const choice = await worktreeChoice(selection, scope, id);
          if (!current(selection) || signal?.aborted) return failure("revoked");
          if (!choice.ok) return choice;
          if (selection.writing) return failure("busy");
          const next = replace(choice.value.target, choice.value);
          const result = await discoverSelection(next, signal, true);
          if (selected !== next || signal?.aborted || revoked || !active()) {
            return { ...failure("revoked"), selection: null };
          }
          if (result.ok && current(next) && result.value.extent === "checkout") {
            acceptOpening(next, result.value);
            return { ok: true, value: undefined, selection: opened(next, result.value) };
          }
          const refused = failure(result.ok ? "changed" : result.error);
          const expected = selection.checkout;
          if (!expected?.checkoutId) {
            invalidate(next, refused.error);
            return { ...refused, selection: null };
          }
          const previous = replace(selection.target, selection.worktree);
          const restored = await reopen(previous, expected, signal);
          return { ...refused, selection: restored.ok ? opened(previous, restored.value) : null };
        } finally {
          selection.openingWorktree = false;
        }
      },
      async pickWorktreeParent(scope, click) {
        const selection = selected;
        if (!selection || !current(selection) || selection.scope !== scope || !takeClick(click, "worktreeParent")) {
          return failure("revoked");
        }
        if (!doors) return failure("unavailable");
        if (selection.pickingParent || selection.writing) return failure("busy");
        selection.plan = undefined;
        selection.parent = undefined;
        selection.pickingParent = true;
        try {
          const path = await doors.pickParent();
          if (!current(selection)) return failure("revoked");
          selection.parent = path ?? undefined;
          return { ok: true, value: path };
        } catch {
          return failure("unavailable");
        } finally {
          selection.pickingParent = false;
        }
      },
      planWorktree(scope, version, action) {
        if ("path" in action && !directChild(selected?.parent, action.path)) {
          return Promise.resolve(failure("worktreeDestination"));
        }
        return versioned({ stream: "plan" }, scope, version,
          (key, attempt) => ipc.planWorktree(key, scope, { version, action, attempt }));
      },
      reflog: (scope, reference) => inspect(scope, "checkingReflog", (key, id) => ipc.reflog(key, id, reference)),
      remotes: scope => inspect(scope, "checkingRemotes", ipc.remotes),
      async syncOptions(scope, version, preferences) {
        const selection = selected;
        if (!owner || !selection || !current(selection) || selection.scope !== scope) return failure("revoked");
        if (selection.graphVersion == null) return failure("notCheckout");
        if (selection.snapshot?.version !== version) return failure("stale");
        if (selection.writing) return failure("busy");
        const catalog: NonNullable<Selection["sync"]> = { version };
        selection.sync = catalog;
        try {
          const value = await ipc.syncOptions(owner, scope, version, preferences, ++attempts.sync);
          if (!current(selection)) return failure("revoked");
          if (selection.sync !== catalog || value.scope !== scope || value.version !== version) return failure("stale");
          catalog.ids = grants(value);
          if (!catalog.ids) return failure("unavailable");
          return { ok: true, value };
        } catch (error) {
          if (!current(selection)) return failure("revoked");
          if (selection.sync !== catalog) return failure("stale");
          const result = failure(error);
          if (result.error === "revoked" || result.error === "changed") invalidate(selection, result.error);
          return result;
        }
      },
      async startSync(scope, version, intentId, click) {
        const selection = selected;
        const key = owner;
        if (!key || !selection || !current(selection) || selection.scope !== scope) return failure("revoked");
        if (selection.writing) return failure("busy");
        const grant = selection.sync?.ids?.get(intentId);
        if (!grant || selection.sync?.version !== version || selection.snapshot?.version !== version) return failure("stale");
        if (!takeClick(click, grant)) return failure("revoked");
        selection.sync = undefined;
        selection.syncing = intentId;
        const id = crypto.randomUUID();
        try {
          return await runOperation<GitSyncResult>(selection, id, () => ipc.startSync(key, scope, version, intentId, id),
            { outcome: "unknown", updated: 0, fetched: [], failure: null });
        } finally {
          selection.syncing = undefined;
        }
      },
      async cancelSync(scope, intentId) {
        const selection = selected;
        if (!owner || !selection || !current(selection) || selection.scope !== scope ||
            !intentId || selection.syncing !== intentId) return;
        await ipc.cancelSync(owner, scope, intentId);
      },
      graph: (scope, version, next, record) => page("history", scope, version, next, record
        ? (key, selectedScope, request) => ipc.graph(key, selectedScope, request, record)
        : ipc.graph),
      async graphWindow(scope, version, source, index) {
        const selection = selected;
        if (!owner || !selection || !current(selection) || selection.scope !== scope) return failure("revoked");
        if (selection.graphVersion !== version || (source !== "history" && source !== "search") ||
            !validIndex(index, 2 ** 32)) return failure("stale");
        const walk = selection[source];
        if (!walk) return { ok: true, value: null };
        if (walk.restoring) return failure("busy");
        walk.restoring = true;
        try {
          const value = await ipc.graphWindow(owner, scope, { version, source, index, attempt: walk.attempt });
          if (!current(selection)) return failure(selection.failure === "changed" ? "changed" : "revoked");
          if (selection[source] !== walk || (value && (value.scope !== scope || value.version !== version))) return failure("stale");
          return { ok: true, value };
        } catch (error) {
          if (!current(selection)) return failure(selection.failure === "changed" ? "changed" : "revoked");
          if (selection[source] !== walk) return failure("stale");
          const result = failure(error);
          if (result.error === "revoked" || result.error === "changed") invalidate(selection, result.error);
          return result;
        } finally {
          walk.restoring = false;
        }
      },
      branchSummary: (scope, version, target) => versioned({ stream: "branchSummary" }, scope, version,
        (key, attempt) => ipc.branchSummary(key, scope, { version, attempt, next: null }, target)),
      search: (scope, version, query, next, record) => page("search", scope, version, next,
        (key, selectedScope, request) => record
          ? ipc.search(key, selectedScope, request, query, record)
          : ipc.search(key, selectedScope, request, query)),
      supportsBranchSolo: true,
      tree: (scope, version, directory, next) => page("tree", scope, version, next,
        (key, selectedScope, request) => ipc.tree(key, selectedScope, request, directory)),
      changes: (scope, version, range, next) => page("changes", scope, version, next,
        (key, selectedScope, request) => ipc.changes(key, selectedScope, request, range), { kind: "commit", range: { ...range } }),
      range(scope, version, choice, next) {
        const pinned = structuredClone(choice);
        return page("changes", scope, version, next,
          (key, selectedScope, request) => ipc.range(key, selectedScope, request, pinned), { kind: "range", choice: pinned });
      },
      async exportPatch(scope, version, patch, click) {
        const selection = selected;
        if (!owner || !selection || !current(selection) || selection.scope !== scope || !takeClick(click, { patch })) {
          return failure("revoked");
        }
        const rows = selection.changes?.rows;
        if (!rows?.count || rows.selection !== patch || selection.graphVersion !== version) return failure("stale");
        try {
          const value = await ipc.exportPatch(owner, scope, { version, selection: patch, attempt: ++attempts.file });
          return { ok: true, value };
        } catch (error) {
          const result = failure(error);
          if (current(selection) && (result.error === "changed" || result.error === "revoked")) invalidate(selection, result.error);
          return result;
        }
      },
      compareCommit: (scope, version, selection, index, signal) => versioned({ stream: "compareCommit", selection, index, signal },
        scope, version, (key, attempt) => ipc.compareCommit(key, scope, { version, attempt, selection, index })),
      file: (scope, version, commit, path) => versioned({ stream: "file" }, scope, version,
        (key, attempt) => ipc.file(key, scope, { version, attempt, commit, path })),
      fileTrace: (scope, version, commit, path, mode, offset) => versioned({ stream: "file" }, scope, version,
        (key, attempt) => ipc.fileTrace(key, scope, { version, attempt, commit, path, mode, offset })),
      reviewAccess: (scope, action) => withReviewScope(scope, owner => ipc.reviewAccess(owner, scope, action)),
      openReviewRound: (scope, version, current, cursor, signal) =>
        withReviewScope(scope, owner => ipc.openReviewRound(owner, scope, version, current, ++attempts.recorded, cursor, signal)),
      compareReviewRound: (scope, version, selection, index, signal) =>
        withReviewScope(scope, owner => ipc.compareReviewRound(owner, scope, version, selection, index, ++attempts.recorded, signal)),
      reviewRound: (scope, version, selection, snapshot, action) =>
        withReviewScope(scope, owner => ipc.reviewRound(owner, scope, version, selection, snapshot, action)),
      async reviewBranch(scope, version, token, snapshot, action) {
        const selection = selected;
        if (!owner || !selection?.scope || scope !== selection.scope || selection.reviewScope !== scope || !current(selection)) {
          return { ok: false, error: "denied" };
        }
        const list = selection.changes;
        const rows = list?.rows;
        const valid = () => selection.changes === list && selection.graphVersion === version;
        if (!valid() || !rows || rows.selection !== token || rows.source.kind !== "range" || rows.source.choice.kind !== "branch") {
          return { ok: false, error: "conflict" };
        }
        const result = await ipc.review(owner, scope, { kind: "range", graph: version, choice: rows.source.choice }, snapshot, action);
        if (!current(selection)) return { ok: false, error: "denied" };
        return valid() ? result : { ok: false, error: "conflict" };
      },
      reviewInputs: (scope, action) => withReviewScope(scope, owner => ipc.reviewInputs(owner, scope, action)),
      async review(file, snapshot, action) {
        const bound = reviews.get(file);
        if (!owner || !selected?.scope || !reviewAllowed(selected) || !bound?.valid()) return { ok: false, error: "denied" };
        const result = await ipc.review(owner, selected.scope, bound.selection, snapshot, action);
        return bound.valid() ? result : { ok: false, error: "denied" };
      },
      compareLocal: (scope, version, index, view, signal) => versioned({ stream: "local", index, view: { ...view }, signal }, scope, version,
        (key, attempt) => ipc.compareLocal(key, scope, { version, index, view, attempt })),
      conflict: (scope, version, index) => versioned({ stream: "conflict", index }, scope, version,
        (key, attempt) => ipc.conflict(key, scope, { version, index, attempt })),
      planIntegration: (scope, version, kind, target, reference, rewrite, mainline) =>
        versioned({ stream: "plan" }, scope, version,
          (key, attempt) => ipc.planIntegration(key, scope, { version, kind, target, reference, attempt,
            ...rewrite && { rewrite }, ...mainline !== undefined && { mainline } })),
      planContact: (scope, version, name, direction, access, purpose) =>
        versioned({ stream: "plan" }, scope, version,
          (key, attempt) => ipc.planContact(key, scope, { version, name, direction, access, purpose, attempt })),
      async inspectContact(scope, token, click) {
        const selection = selected;
        const key = owner;
        if (!key || !selection || !current(selection) || selection.scope !== scope || !takeClick(click, { token })) {
          return failure("revoked");
        }
        const plan = selection.plan;
        if (!token || plan?.planKind !== "contact" || plan.planToken !== token) return failure("stale");
        plan.planToken = undefined;
        plan.inspecting = token;
        const superseded = () => failure(selection.contactCancellation?.attempt === plan.attempt &&
          attempts.plan === plan.attempt ? "remoteCancelled" : "stale");
        try {
          const value = await ipc.inspectContact(key, scope, token);
          if (!current(selection)) return failure("revoked");
          if (selection.plan !== plan) return superseded();
          if (value.scope !== scope || value.version !== selection.snapshot?.version) return failure("stale");
          if ("kind" in value || "reference" in value || ("changes" in value && value.changes.length)) {
            if (!value.token || value.token === token) return failure("stale");
            plan.planToken = value.token;
            plan.planKind = "reference" in value && value.history?.mode === "diverged" ? "diverged" : "operation";
          }
          return { ok: true, value };
        } catch (error) {
          if (!current(selection)) return failure("revoked");
          if (selection.plan !== plan) return superseded();
          const result = failure(error);
          if (result.error === "revoked" || result.error === "changed") invalidate(selection, result.error);
          return result;
        } finally {
          if (selection.plan === plan && !plan.planToken) selection.plan = undefined;
        }
      },
      async acknowledgePush(scope, id, click) {
        const selection = selected;
        const key = owner;
        if (!key || !selection || !current(selection) || selection.scope !== scope || !takeClick(click, { reminder: id })) {
          return failure("revoked");
        }
        try {
          await ipc.acknowledgePush(key, scope, id);
          if (!current(selection)) return failure("revoked");
          return { ok: true, value: undefined };
        } catch (error) {
          return failure(error);
        }
      },
      async cancelContact(scope, token) {
        const selection = selected;
        if (!token || !owner || !selection || !current(selection) || selection.scope !== scope) return;
        const plan = selection.plan;
        if (plan && (plan.planKind === "contact" || plan.inspecting !== undefined) &&
            (plan.planToken === token || plan.inspecting === token)) {
          // Retire both the contact and any resulting grant before crossing IPC.
          selection.plan = undefined;
          selection.contactCancellation = { attempt: plan.attempt, token };
        }
        const cancel = selection.contactCancellation;
        if (cancel?.token !== token) return;
        try {
          cancel.request ??= ipc.cancelContact(owner, scope, token);
          await cancel.request;
        } catch (error) {
          cancel.request = undefined;
          throw error;
        }
      },
      planRemote: (scope, version, action) =>
        versioned({ stream: "plan" }, scope, version,
          (key, attempt) => ipc.planRemote(key, scope, { version, action, attempt })),
      submodules: async (scope, version) => {
        if (!selected || !current(selected) || selected.scope !== scope) return failure("revoked");
        if (selected.snapshot?.version !== version) return failure("stale");
        return inspect(scope, "checkingSubmodules", (key, id) => ipc.submodules(key, id, version));
      },
      planSubmodule: (scope, version, { path, index, current, access }) =>
        versioned({ stream: "plan" }, scope, version,
          (key, attempt) => ipc.planSubmodule(key, scope, { version, path, index, current, access, attempt })),
      discardPoints: (scope, version) => points(scope, version, "discard", ipc.discardPoints),
      planDiscard: (scope, version, action) =>
        versioned({ stream: "plan" }, scope, version,
          (key, attempt) => ipc.planDiscard(key, scope, { version, action, attempt })),
      async exportRecovery(scope, version, kind, id, click) {
        const selection = selected;
        if (!owner || !selection || !current(selection) || selection.scope !== scope ||
            !takeClick(click, { recovery: kind + "/" + id })) return failure("revoked");
        if ((kind !== "reset" && kind !== "discard") || selection.snapshot?.version !== version ||
            !selection.recoveryPoints?.[kind]?.has(id)) return failure("stale");
        if (selection.writing) return failure("busy");
        selection.writing = true;
        try {
          const value = await ipc.exportRecovery(owner, scope, { kind, id, version });
          return current(selection) ? { ok: true, value } : failure("revoked");
        } catch (error) {
          if (!current(selection)) return failure("revoked");
          const result = failure(error);
          if (result.error === "changed" || result.error === "revoked") invalidate(selection, result.error);
          return result;
        } finally {
          selection.writing = false;
        }
      },
      resetPoints: (scope, version) => points(scope, version, "reset", ipc.resetPoints),
      planReset: (scope, version, action) =>
        versioned({ stream: "plan" }, scope, version,
          (key, attempt) => ipc.planReset(key, scope, { version, action, attempt })),
      stashes: (scope, version) => inspect(scope, "checkingStashes", (key, id) => ipc.stashes(key, id, version)),
      planStash: (scope, version, action) =>
        versioned({ stream: "plan" }, scope, version,
          (key, attempt) => ipc.planStash(key, scope, { version, action, attempt })),
      tag: (scope, version, name) => inspect(scope, "checkingTag", (key, id) => ipc.tag(key, id, version, name)),
      planTag: (scope, version, action) =>
        versioned({ stream: "plan" }, scope, version,
          (key, attempt) => ipc.planTag(key, scope, { version, action, attempt })),
      planBranch: (scope, version, action, target, reference) =>
        versioned({ stream: "plan", branch: true }, scope, version,
          (key, attempt) => ipc.planBranch(key, scope, { version, action, target, reference, attempt })),
      async startPlan(scope, token, click) {
        const selection = selected;
        const key = owner;
        if (!key || !selection || !current(selection) || selection.scope !== scope || !takeClick(click, { token })) {
          return failure("revoked");
        }
        if (selection.writing) return failure("busy");
        if (!token || selection.plan?.planToken !== token || selection.plan.planKind !== "operation") return failure("stale");
        selection.plan = undefined;
        selection.parent = undefined;
        const id = crypto.randomUUID();
        return runOperation(selection, id, () => ipc.startPlan(key, scope, { id, token }), "unknown");
      },
      async applyConflict(scope, version, action, token, click) {
        const selection = selected;
        const key = owner;
        if (!key || !selection || !current(selection) || selection.scope !== scope || !takeClick(click, action)) {
          return failure("revoked");
        }
        if (selection.writing) return failure("busy");
        if (selection.graphVersion == null) return failure("notCheckout");
        if (selection.snapshot?.version !== version) return failure("stale");
        if (action.kind === "resolve") {
          if (!validIndex(action.index, selection.snapshot.count)) return failure("stale");
          const grant = selection.conflict?.resolution;
          if ((token !== null || grant?.index === action.index) &&
              (grant?.index !== action.index || token !== grant.token)) return failure("stale");
        } else if (token !== null) return failure("stale");
        const receiptId = crypto.randomUUID();
        const attempt = selection.conflictAttempt = (selection.conflictAttempt ?? 0) + 1;
        selection.conflict = undefined;
        return runOperation(selection, receiptId, () =>
          ipc.applyConflict(key, scope, { id: receiptId, version, action, token, attempt }), "unknown");
      },
      async saveResolution(scope, version, index, token, text, click) {
        const selection = selected;
        const key = owner;
        if (!key || !selection || !current(selection) || selection.scope !== scope || !takeClick(click, "resolution")) {
          return failure("revoked");
        }
        if (selection.writing) return failure("busy");
        if (selection.graphVersion == null) return failure("notCheckout");
        const grant = selection.conflict?.resolution;
        if (!grant || grant.index !== index || grant.token !== token || selection.snapshot?.version !== version) {
          return failure("stale");
        }
        if (typeof text !== "string" || text.includes("\0")) return failure("resolutionUnsupported");
        if (text.length > maxResolutionBytes || new TextEncoder().encode(text).length > maxResolutionBytes) {
          return failure("resolutionTooLarge");
        }
        selection.conflict = undefined;
        selection.writing = true;
        try {
          const value = await ipc.saveResolution(key, scope, { version, index, token, text });
          return { ok: true, value: value === "saved" ? "saved" : "unknown" };
        } catch (error) {
          const result = failure(error);
          if (result.error === "unavailable" && error !== "unavailable") return { ok: true, value: "unknown" };
          return result;
        } finally {
          selection.writing = false;
        }
      },
      planCommit(scope, version, message, amend, publicKey) {
        if (publicKey !== null && (typeof publicKey !== "string" ||
            !/^ssh-ed25519 [a-zA-Z0-9+/]{68}$/.test(publicKey))) return Promise.resolve(failure("commitSigning"));
        return versioned({ stream: "plan" }, scope, version,
          (key, attempt) => ipc.planCommit(key, scope, { version, message, amend, publicKey, attempt }));
      },
      async publishCommit(scope, token, click) {
        const selection = selected;
        const key = owner;
        if (!key || !selection || !current(selection) || selection.scope !== scope || !takeClick(click, { token })) {
          return failure("revoked");
        }
        if (selection.writing) return failure("busy");
        if (!token || selection.plan?.planKind !== "commit" || selection.plan.planToken !== token) return failure("stale");
        selection.plan = undefined;
        selection.publishing = token;
        try {
          return await runCommit(selection, id => ipc.publishCommit(key, scope, { id, token }));
        } finally {
          selection.publishing = undefined;
        }
      },
      async cancelCommit(scope, token) {
        const selection = selected;
        if (token && owner && selection && current(selection) && selection.scope === scope && selection.publishing === token) {
          await ipc.cancelCommit(owner, scope, token);
        }
      },
      async commit(scope, version, message, click) {
        const selection = selected;
        const key = owner;
        if (!key || !selection || !current(selection) || selection.scope !== scope || !takeClick(click, "commit")) {
          return failure("revoked");
        }
        if (selection.writing) return failure("busy");
        if (selection.graphVersion == null) return failure("notCheckout");
        if (!selection.snapshot || selection.snapshot.version !== version) return failure("stale");
        if (typeof message !== "string" || !message.trim() || message.includes("\0") ||
            new TextEncoder().encode(message).length > 65536) return failure("commitMessage");
        const attempt = selection.commitAttempt = (selection.commitAttempt ?? 0) + 1;
        return runCommit(selection, id => ipc.commit(key, scope, { id, version, message, attempt }));
      },
      async changeIndex(scope, version, action, choice, click, signal, publishing) {
        const selection = selected;
        const key = owner;
        if (!key || !selection || !current(selection) || selection.scope !== scope || !takeClick(click, action)) {
          return failure("revoked");
        }
        if (selection.writing) return failure("busy");
        if (selection.graphVersion == null) return failure("notCheckout");
        const snapshot = selection.snapshot;
        if (!snapshot || snapshot.version !== version) return failure("stale");
        const local = selection.local;
        let target: WireSelection;
        if (choice.kind === "files") {
          const indices = [...choice.indices];
          if (!indices.length || indices.some(index => !validIndex(index, snapshot.count))) return failure("stale");
          target = { kind: "files", indices };
        } else if (choice.kind === "lines") {
          if (!local || compared.get(choice.comparison) !== local ||
              !validIndex(choice.index, snapshot.count) || !choice.ranges.length) return failure("stale");
          if (choice.ranges.length > 50_000) return failure("indexTooLarge");
          const ranges = choice.ranges.map(({ edit, side, start, end }) => ({ edit, side, start, end }));
          target = { kind: "lines", comparison: local.attempt, index: choice.index, ranges };
        } else return failure("stale");
        if (signal.aborted) return { ok: true, value: "cancelled" };
        selection.writing = true;
        try {
          const plan = await ipc.prepareIndex(key, scope, { version, action, selection: target, attempt: ++writeAttempt });
          const valid = () => current(selection) && selection.snapshot?.version === version &&
            (target.kind === "files" || selection.local === local) && plan.action === action && plan.changes.length > 0;
          if (!signal.aborted && valid()) publishing(plan.id, plan.changes);
          if (signal.aborted || !valid()) {
            await ipc.decideIndex(key, scope, plan.id, "cancel").catch(() => {});
            return signal.aborted ? { ok: true, value: "cancelled" } : failure("stale");
          }
          // No retries of Apply. If transport failed, only ask for the
          // result. Losing the response does not imply the index is intact.
          const outcome = await ipc.decideIndex(key, scope, plan.id, "apply").catch(async error => {
            if (error === "unavailable" || failure(error).error !== "unavailable") throw error;
            return ipc.decideIndex(key, scope, plan.id, "status").catch(() => "unknown" as const);
          });
          return { ok: true, value: outcome === "ready" || outcome === "applying" ? "unknown" : outcome };
        } catch (error) {
          return failure(error);
        } finally {
          selection.writing = false;
        }
      },
      waitForChange: (scope) => read(scope, "waiting", ipc.wait),
      close(scope) {
        if (!selected || typeof scope !== "string" || selected.scope !== scope) return;
        clearSelection();
        retireOwner();
      },
    };

    return {
      service,
      revoke() {
        if (revoked) return;
        revoked = true;
        clearSelection();
        retireOwner();
      },
    };
  };
}
