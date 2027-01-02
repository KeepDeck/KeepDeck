import { invoke } from "@tauri-apps/api/core";
import type {
  GitCommitRange, GitLocalView, GitRangeChoice, GitReviewAccessAction, GitReviewAccessAnswer,
  GitReviewAction, GitReviewAnswer, GitReviewFailure,
  GitReviewInputAction, GitReviewInputAnswer,
} from "@keepdeck/plugin-api";
import type { InputAnswer } from "./generated/discussionInputs/InputAnswer";
import type { InputRequest } from "./generated/discussionInputs/InputRequest";

export type ReviewSource = { kind: "commit"; range: GitCommitRange } | { kind: "range"; choice: GitRangeChoice };
export type ReviewSelection =
  | { kind: "local"; view: GitLocalView; attempt: number; index: number; version: string }
  | (ReviewSource & { graph: string; index: number })
  | { kind: "range"; graph: string; choice: Extract<GitRangeChoice, { kind: "branch" }> };

export function reviewGit(owner: string, key: string, selection: ReviewSelection,
  snapshot: string | null, action: GitReviewAction): Promise<GitReviewAnswer> {
  return send<Omit<Extract<GitReviewAnswer, { ok: true }>, "ok">>(owner, key, selection, snapshot, action);
}

export async function reviewAccessGit(owner: string, key: string, action: GitReviewAccessAction): Promise<GitReviewAccessAnswer> {
  // The built-in plugin runs as JavaScript. Keep the comparison-free wire
  // surface narrow even when a caller bypasses its TypeScript contract.
  if (!(action?.kind === "reviews" || action?.kind === "discussions" || action?.kind === "openDiscussions" || action?.kind === "discussedReviews" || action?.kind === "pastDrafts" || action?.kind === "discardDraft" ||
    action?.kind === "notify" || action?.kind === "notificationDeliveries" || action?.kind === "retryNotification" ||
    (action?.kind === "review" && (action.page?.kind === "replies" || action.page?.kind === "earlierReplies" || (action.page?.kind === "rounds" && action.page.after === 0))) ||
    (action?.kind === "assign" && action.assignmentUuid === null && typeof action.expectedEpoch === "string"))) {
    return { ok: false, error: "denied" };
  }
  return send<Omit<Extract<GitReviewAccessAnswer, { ok: true }>, "ok">>(owner, key, null, null, action);
}

export async function reviewInputsGit(owner: string, key: string, action: GitReviewInputAction): Promise<GitReviewInputAnswer> {
  try {
    const request: InputRequest = action;
    const value = await invoke<InputAnswer>("review_inputs", { owner, key, action: request });
    return { ...value, ok: true };
  } catch (reason) {
    return { ok: false, error: reviewFailure(reason) };
  }
}

async function send<T>(owner: string, key: string, selection: ReviewSelection | null, snapshot: string | null,
  action: GitReviewAction | GitReviewAccessAction): Promise<(T & { ok: true }) | { ok: false; error: GitReviewFailure }> {
  try {
    const value = await invoke<T>("review_git", { owner, key, query: { selection, snapshot, action } });
    return { ...value, ok: true };
  } catch (reason) {
    return { ok: false, error: reviewFailure(reason) };
  }
}

function reviewFailure(reason: unknown): GitReviewFailure {
  return reason === "conflict" || reason === "quotaExceeded" || reason === "invalid" ||
    reason === "denied" || reason === "missing" ? reason : "unavailable";
}
