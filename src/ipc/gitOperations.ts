import { invoke } from "@tauri-apps/api/core";
import type { GitComparison } from "./generated/gitOperations/GitComparison";
import type { GitGraphPage } from "./generated/gitOperations/GitGraphPage";
import type { GitGraphRequest } from "./generated/gitOperations/GitGraphRequest";
import type { GitLocalRequest } from "./generated/gitOperations/GitLocalRequest";
import type { GitNotice } from "./generated/gitOperations/GitNotice";
import type { GitScope } from "./generated/gitOperations/GitScope";
import type { GitSnapshot } from "./generated/gitOperations/GitSnapshot";
import type { GitTreeDirectory } from "./generated/gitOperations/GitTreeDirectory";
import type { GitTreePage } from "./generated/gitOperations/GitTreePage";
import type { GitTarget } from "./generated/gitOperations/GitTarget";

/** Only the host holds the activation key. */
export const gitOperations = {
  bind: () => invoke<string>("git_operations_bind"),
  revoke: (owner: string) => invoke<void>("git_operations_revoke", { owner }),
  discover: (owner: string, target: GitTarget, selection: number) =>
    invoke<GitScope>("git_operations_discover", { owner, target, selection }),
  wait: (owner: string, scope: string) =>
    invoke<GitNotice>("git_operations_wait", { owner, scope }),
  snapshot: (owner: string, scope: string) =>
    invoke<GitSnapshot>("git_operations_snapshot", { owner, scope }),
  graph: (owner: string, scope: string, request: GitGraphRequest) =>
    invoke<GitGraphPage>("git_operations_graph", { owner, scope, request }),
  tree: (owner: string, scope: string, request: GitGraphRequest, directory: GitTreeDirectory) =>
    invoke<GitTreePage>("git_operations_tree", { owner, scope, request, directory }),
  compareLocal: (owner: string, scope: string, request: GitLocalRequest) =>
    invoke<GitComparison>("git_operations_compare_local", { owner, scope, request }),
};
