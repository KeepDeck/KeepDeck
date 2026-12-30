import { invoke } from "@tauri-apps/api/core";
import type {
  GitCommitRange, GitLocalView, GitRangeChoice, GitReviewAccessAction, GitReviewAccessAnswer,
  GitReviewAction, GitReviewAnswer, GitReviewFailure,
} from "@keepdeck/plugin-api";

export type ReviewSource = { kind: "commit"; range: GitCommitRange } | { kind: "range"; choice: GitRangeChoice };
export type ReviewSelection =
  | { kind: "local"; view: GitLocalView; attempt: number; index: number; version: string }
  | (ReviewSource & { graph: string; index: number });

export function reviewGit(owner: string, key: string, selection: ReviewSelection,
  snapshot: string | null, action: GitReviewAction): Promise<GitReviewAnswer> {
  return send<Omit<Extract<GitReviewAnswer, { ok: true }>, "ok">>(owner, key, selection, snapshot, action);
}

export async function reviewAccessGit(owner: string, key: string, action: GitReviewAccessAction): Promise<GitReviewAccessAnswer> {
  // The built-in plugin runs as JavaScript. Keep the comparison-free wire
  // surface narrow even when a caller bypasses its TypeScript contract.
  if (!(action?.kind === "reviews" ||
    (action?.kind === "review" && action.page?.kind === "rounds" && action.page.after === 0) ||
    (action?.kind === "assign" && action.assignmentUuid === null && typeof action.expectedEpoch === "string"))) {
    return { ok: false, error: "denied" };
  }
  return send<Omit<Extract<GitReviewAccessAnswer, { ok: true }>, "ok">>(owner, key, null, null, action);
}

async function send<T>(owner: string, key: string, selection: ReviewSelection | null, snapshot: string | null,
  action: GitReviewAction): Promise<(T & { ok: true }) | { ok: false; error: GitReviewFailure }> {
  try {
    const value = await invoke<T>("review_git", { owner, key, query: { selection, snapshot, action } });
    return { ...value, ok: true };
  } catch (reason) {
    const error: GitReviewFailure = reason === "conflict" || reason === "quotaExceeded" || reason === "invalid"
      || reason === "denied" || reason === "missing" ? reason : "unavailable";
    return { ok: false, error };
  }
}
