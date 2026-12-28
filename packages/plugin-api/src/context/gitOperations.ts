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
  extent: GitExtent;
  linked: boolean;
  head: GitHead;
}

export type GitFailure = "unavailable" | "revoked" | "changed" | "notCheckout" | "busy";
export type GitResult = { ok: true; value: GitScope } | { ok: false; error: GitFailure };

/** Available to the shipped Git plugin after activation. Each discovery
 * supersedes the last selection, including when discovery fails. Omit the
 * team for the workspace folder. A missing team never selects its parent. */
export interface GitOperations {
  discover(workspace: WorkspaceRef, teamId?: string): Promise<GitResult>;
  inspect(scope: string): Promise<GitResult>;
}
