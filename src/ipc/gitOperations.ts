import {
  compareReviewRoundGit, openReviewRoundGit, reviewAccessGit, reviewGit, reviewInputsGit, reviewRoundGit,
} from "./gitReview";
import { invoke } from "@tauri-apps/api/core";
import type { GitReflog } from "./generated/gitOperations/GitReflog";
import type { GitContact } from "./generated/gitOperations/GitContact";
import type { GitSyncPreferences } from "./generated/gitOperations/GitSyncPreferences";
import type { GitSyncOptions } from "./generated/gitOperations/GitSyncOptions";
import type { GitSyncResult } from "./generated/gitOperations/GitSyncResult";
import type { GitContactRequest } from "./generated/gitOperations/GitContactRequest";
import type { GitInspection } from "./generated/gitOperations/GitInspection";
import type { GitCommitPlan } from "./generated/gitOperations/GitCommitPlan";
import type { GitCommitPlanRequest } from "./generated/gitOperations/GitCommitPlanRequest";
import type { GitCommitResult } from "./generated/gitOperations/GitCommitResult";
import type { GitLocalCommitRequest } from "./generated/gitOperations/GitLocalCommitRequest";
import type { GitRangeChoice } from "./generated/gitOperations/GitRangeChoice";
import type { GitRangeExport } from "./generated/gitOperations/GitRangeExport";
import type { GitCommitPage } from "./generated/gitOperations/GitCommitPage";
import type { GitCommitRange } from "./generated/gitOperations/GitCommitRange";
import type { GitCommitRequest } from "./generated/gitOperations/GitCommitRequest";
import type { GitComparison } from "./generated/gitOperations/GitComparison";
import type { GitTag } from "./generated/gitOperations/GitTag";
import type { GitSubmodule } from "./generated/gitOperations/GitSubmodule";
import type { GitSubmoduleRequest } from "./generated/gitOperations/GitSubmoduleRequest";
import type { GitSubmodulePreview } from "./generated/gitOperations/GitSubmodulePreview";
import type { GitDiscardPoint } from "./generated/gitOperations/GitDiscardPoint";
import type { GitDiscardRequest } from "./generated/gitOperations/GitDiscardRequest";
import type { discard as GitDiscardPlan } from "./generated/gitOperations/discard";
import type { GitRecoveryExport } from "./generated/gitOperations/GitRecoveryExport";
import type { GitResetPoint } from "./generated/gitOperations/GitResetPoint";
import type { GitResetRequest } from "./generated/gitOperations/GitResetRequest";
import type { reset as GitResetPlan } from "./generated/gitOperations/reset";
import type { GitStashEntry } from "./generated/gitOperations/GitStashEntry";
import type { GitStashRequest } from "./generated/gitOperations/GitStashRequest";
import type { stash as GitStashPlan } from "./generated/gitOperations/stash";
import type { GitTagRequest } from "./generated/gitOperations/GitTagRequest";
import type { tag as GitTagPlan } from "./generated/gitOperations/tag";
import type { branch as GitBranchPlan } from "./generated/gitOperations/branch";
import type { GitWorktree } from "./generated/gitOperations/GitWorktree";
import type { GitProjectWorktrees } from "./generated/gitOperations/GitProjectWorktrees";
import type { worktree as GitWorktreePlan } from "./generated/gitOperations/worktree";
import type { GitWorktreeRequest } from "./generated/gitOperations/GitWorktreeRequest";
import type { GitRemote } from "./generated/gitOperations/GitRemote";
import type { remote as GitRemotePlan } from "./generated/gitOperations/remote";
import type { GitRemoteRequest } from "./generated/gitOperations/GitRemoteRequest";
import type { GitBranchRequest } from "./generated/gitOperations/GitBranchRequest";
import type { GitIntegrationPlan } from "./generated/gitOperations/GitIntegrationPlan";
import type { GitPlanRequest } from "./generated/gitOperations/GitPlanRequest";
import type { GitStartRequest } from "./generated/gitOperations/GitStartRequest";
import type { GitConflictActionRequest } from "./generated/gitOperations/GitConflictActionRequest";
import type { GitConflictOutcome } from "./generated/gitOperations/GitConflictOutcome";
import type { GitConflictFile } from "./generated/gitOperations/GitConflictFile";
import type { GitConflictRequest } from "./generated/gitOperations/GitConflictRequest";
import type { GitResolutionRequest } from "./generated/gitOperations/GitResolutionRequest";
import type { GitResolutionOutcome } from "./generated/gitOperations/GitResolutionOutcome";
import type { GitFile } from "./generated/gitOperations/GitFile";
import type { GitFileRequest } from "./generated/gitOperations/GitFileRequest";
import type { GitTraceRequest } from "./generated/gitOperations/GitTraceRequest";
import type { GitTracePage } from "./generated/gitOperations/GitTracePage";
import type { GitGraphPage } from "./generated/gitOperations/GitGraphPage";
import type { GitGraphRequest } from "./generated/gitOperations/GitGraphRequest";
import type { GitGraphRecord } from "./generated/gitOperations/GitGraphRecord";
import type { GitGraphWindowPage } from "./generated/gitOperations/GitGraphWindowPage";
import type { GitGraphWindowRequest } from "./generated/gitOperations/GitGraphWindowRequest";
import type { GitBranchSummary } from "./generated/gitOperations/GitBranchSummary";
import type { GitBranchTarget } from "./generated/gitOperations/GitBranchTarget";
import type { GitIndexDecision } from "./generated/gitOperations/GitIndexDecision";
import type { GitIndexOutcome } from "./generated/gitOperations/GitIndexOutcome";
import type { GitIndexPlan } from "./generated/gitOperations/GitIndexPlan";
import type { GitIndexRequest } from "./generated/gitOperations/GitIndexRequest";
import type { GitLocalRequest } from "./generated/gitOperations/GitLocalRequest";
import type { GitNotice } from "./generated/gitOperations/GitNotice";
import type { GitScope } from "./generated/gitOperations/GitScope";
import type { GitSearch } from "./generated/gitOperations/GitSearch";
import type { GitCommitRequirements } from "./generated/gitOperations/GitCommitRequirements";
import type { GitSnapshot } from "./generated/gitOperations/GitSnapshot";
import type { GitTreeDirectory } from "./generated/gitOperations/GitTreeDirectory";
import type { GitTreePage } from "./generated/gitOperations/GitTreePage";
import type { GitSetup } from "./generated/gitOperations/GitSetup";
import type { GitTarget } from "./generated/gitOperations/GitTarget";

/** Only the host holds the activation key. */
export const gitOperations = {
  review: reviewGit,
  reviewAccess: reviewAccessGit,
  reviewInputs: reviewInputsGit,
  openReviewRound: openReviewRoundGit,
  compareReviewRound: compareReviewRoundGit,
  reviewRound: reviewRoundGit,
  bind: () => invoke<string>("git_operations_bind"),
  revoke: (owner: string) => invoke<void>("git_operations_revoke", { owner }),
  discover: (owner: string, target: GitTarget, selection: number, expectedFolderPath?: string) =>
    invoke<GitScope>("git_operations_discover", { owner, target, selection, ...(expectedFolderPath !== undefined && { expectedFolderPath }) }),
  setup: (owner: string, selection: number, request: GitSetup) =>
    invoke<GitConflictOutcome>("git_operations_setup", { owner, selection, request }),
  cancelSetup: (owner: string, selection: number) =>
    invoke<void>("git_operations_cancel_setup", { owner, selection }),
  wait: (owner: string, scope: string) =>
    invoke<GitNotice>("git_operations_wait", { owner, scope }),
  snapshot: (owner: string, scope: string) =>
    invoke<GitSnapshot>("git_operations_snapshot", { owner, scope }),
  submodules: (owner: string, scope: string, version: string) =>
    invoke<GitSubmodule[]>("git_operations_submodules", { owner, scope, version }),
  planSubmodule: (owner: string, scope: string, request: GitSubmoduleRequest) =>
    invoke<GitSubmodulePreview>("git_operations_plan_submodule", { owner, scope, request }),
  discardPoints: (owner: string, scope: string, version: string) =>
    invoke<GitDiscardPoint[]>("git_operations_discard_points", { owner, scope, version }),
  planDiscard: (owner: string, scope: string, request: GitDiscardRequest) =>
    invoke<GitDiscardPlan>("git_operations_plan_discard", { owner, scope, request }),
  exportRecovery: (owner: string, scope: string, request: GitRecoveryExport) =>
    invoke<string | null>("git_operations_export_recovery", { owner, scope, request }),
  resetPoints: (owner: string, scope: string, version: string) =>
    invoke<GitResetPoint[]>("git_operations_reset_points", { owner, scope, version }),
  planReset: (owner: string, scope: string, request: GitResetRequest) =>
    invoke<GitResetPlan>("git_operations_plan_reset", { owner, scope, request }),
  stashes: (owner: string, scope: string, version: string) =>
    invoke<GitStashEntry[]>("git_operations_stashes", { owner, scope, version }),
  planStash: (owner: string, scope: string, request: GitStashRequest) =>
    invoke<GitStashPlan>("git_operations_plan_stash", { owner, scope, request }),
  tag: (owner: string, scope: string, version: string, name: string) =>
    invoke<GitTag>("git_operations_tag", { owner, scope, version, name }),
  planTag: (owner: string, scope: string, request: GitTagRequest) =>
    invoke<GitTagPlan>("git_operations_plan_tag", { owner, scope, request }),
  reflog: (owner: string, scope: string, reference: string | null) =>
    invoke<GitReflog>("git_operations_reflog", { owner, scope, reference }),
  planContact: (owner: string, scope: string, request: GitContactRequest) =>
    invoke<GitContact>("git_operations_plan_contact", { owner, scope, request }),
  inspectContact: (owner: string, scope: string, token: string) =>
    invoke<GitInspection>("git_operations_inspect_contact", { owner, scope, token }),
  acknowledgePush: (owner: string, scope: string, id: string) =>
    invoke<void>("git_operations_acknowledge_push", { owner, scope, id }),
  cancelContact: (owner: string, scope: string, token: string) =>
    invoke<void>("git_operations_cancel_contact", { owner, scope, token }),
  syncOptions: (owner: string, scope: string, version: string, preferences: GitSyncPreferences, attempt: number) =>
    invoke<GitSyncOptions>("git_operations_sync_options", { owner, scope, version, preferences, attempt }),
  startSync: (owner: string, scope: string, version: string, intentId: string, receiptId: string) =>
    invoke<GitSyncResult>("git_operations_start_sync", { owner, scope, version, intentId, receiptId }),
  cancelSync: (owner: string, scope: string, intentId: string) =>
    invoke<void>("git_operations_cancel_sync", { owner, scope, intentId }),
  planCommit: (owner: string, scope: string, request: GitCommitPlanRequest) =>
    invoke<GitCommitPlan>("git_operations_plan_commit", { owner, scope, request }),
  publishCommit: (owner: string, scope: string, request: GitStartRequest) =>
    invoke<GitCommitResult>("git_operations_publish_commit", { owner, scope, request }),
  cancelCommit: (owner: string, scope: string, token: string) =>
    invoke<void>("git_operations_cancel_commit", { owner, scope, token }),
  commit: (owner: string, scope: string, request: GitLocalCommitRequest) =>
    invoke<GitCommitResult>("git_operations_commit", { owner, scope, request }),
  commitRequirements: (owner: string, scope: string) =>
    invoke<GitCommitRequirements>("git_operations_commit_requirements", { owner, scope }),
  graph: (owner: string, scope: string, request: GitGraphRequest, record?: GitGraphRecord) =>
    invoke<GitGraphPage>("git_operations_graph", { owner, scope, request, ...(record && { record }) }),
  graphWindow: (owner: string, scope: string, request: GitGraphWindowRequest) =>
    invoke<GitGraphWindowPage | null>("git_operations_graph_window", { owner, scope, request }),
  branchSummary: (owner: string, scope: string, request: GitGraphRequest, target: GitBranchTarget) =>
    invoke<GitBranchSummary>("git_operations_branch_summary", { owner, scope, request, target }),
  search: (owner: string, scope: string, request: GitGraphRequest, query: GitSearch, record?: GitGraphRecord) =>
    invoke<GitGraphPage>("git_operations_search", { owner, scope, request, query, ...(record && { record }) }),
  tree: (owner: string, scope: string, request: GitGraphRequest, directory: GitTreeDirectory) =>
    invoke<GitTreePage>("git_operations_tree", { owner, scope, request, directory }),
  changes: (owner: string, scope: string, request: GitGraphRequest, range: GitCommitRange) =>
    invoke<GitCommitPage>("git_operations_changes", { owner, scope, request, range }),
  range: (owner: string, scope: string, request: GitGraphRequest, choice: GitRangeChoice) =>
    invoke<GitCommitPage>("git_operations_range", { owner, scope, request, choice }),
  exportPatch: (owner: string, scope: string, request: GitRangeExport) =>
    invoke<"saved" | "cancelled">("git_operations_export_patch", { owner, scope, request }),
  compareCommit: (owner: string, scope: string, request: GitCommitRequest) =>
    invoke<GitComparison>("git_operations_compare_commit", { owner, scope, request }),
  file: (owner: string, scope: string, request: GitFileRequest) =>
    invoke<GitFile>("git_operations_file", { owner, scope, request }),
  fileTrace: (owner: string, scope: string, request: GitTraceRequest) =>
    invoke<GitTracePage>("git_operations_file_trace", { owner, scope, request }),
  prepareIndex: (owner: string, scope: string, request: GitIndexRequest) =>
    invoke<GitIndexPlan>("git_operations_prepare_index", { owner, scope, request }),
  decideIndex: (owner: string, scope: string, id: string, decision: GitIndexDecision) =>
    invoke<GitIndexOutcome>("git_operations_decide_index", { owner, scope, id, decision }),
  cancelComparison: (owner: string, scope: string, local: boolean, attempt: number) =>
    invoke<void>("git_operations_cancel_comparison", { owner, scope, local, attempt }),
  compareLocal: (owner: string, scope: string, request: GitLocalRequest) =>
    invoke<GitComparison>("git_operations_compare_local", { owner, scope, request }),
  conflict: (owner: string, scope: string, request: GitConflictRequest) =>
    invoke<GitConflictFile>("git_operations_conflict", { owner, scope, request }),
  planIntegration: (owner: string, scope: string, request: GitPlanRequest) =>
    invoke<GitIntegrationPlan>("git_operations_plan_integration", { owner, scope, request }),
  worktrees: (owner: string, scope: string, opening?: string) =>
    invoke<GitWorktree[]>("git_operations_worktrees", { owner, scope, opening }),
  projectWorktrees: (owner: string, scope: string, vacantSelection?: number) =>
    invoke<GitProjectWorktrees>("git_operations_project_worktrees", { owner, scope, vacantSelection }),
  planWorktree: (owner: string, scope: string, request: GitWorktreeRequest) =>
    invoke<GitWorktreePlan>("git_operations_plan_worktree", { owner, scope, request }),
  remotes: (owner: string, scope: string) =>
    invoke<GitRemote[]>("git_operations_remotes", { owner, scope }),
  planRemote: (owner: string, scope: string, request: GitRemoteRequest) =>
    invoke<GitRemotePlan>("git_operations_plan_remote", { owner, scope, request }),
  planBranch: (owner: string, scope: string, request: GitBranchRequest) =>
    invoke<GitBranchPlan>("git_operations_plan_branch", { owner, scope, request }),
  startPlan: (owner: string, scope: string, request: GitStartRequest) =>
    invoke<GitConflictOutcome>("git_operations_start_plan", { owner, scope, request }),
  applyConflict: (owner: string, scope: string, request: GitConflictActionRequest) =>
    invoke<GitConflictOutcome>("git_operations_apply_conflict", { owner, scope, request }),
  saveResolution: (owner: string, scope: string, request: GitResolutionRequest) =>
    invoke<GitResolutionOutcome>("git_operations_save_resolution", { owner, scope, request }),
};
