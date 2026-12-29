import { invoke } from "@tauri-apps/api/core";
import type {
  GitCommitRange, GitLocalView, GitRangeChoice, GitReviewAction, GitReviewAnswer, GitReviewFailure,
} from "@keepdeck/plugin-api";

export type ReviewSource = { kind: "commit"; range: GitCommitRange } | { kind: "range"; choice: GitRangeChoice };
export type ReviewSelection =
  | { kind: "local"; view: GitLocalView; attempt: number; index: number; version: string }
  | (ReviewSource & { graph: string; index: number });

export async function reviewGit(owner: string, key: string, selection: ReviewSelection,
  snapshot: string | null, action: GitReviewAction): Promise<GitReviewAnswer> {
  try {
    const value = await invoke<Omit<Extract<GitReviewAnswer, { ok: true }>, "ok">>("review_git",
      { owner, key, query: { selection, snapshot, action } });
    return { ...value, ok: true };
  } catch (reason) {
    const error: GitReviewFailure = reason === "conflict" || reason === "quotaExceeded" || reason === "invalid"
      || reason === "denied" || reason === "missing" ? reason : "unavailable";
    return { ok: false, error };
  }
}
