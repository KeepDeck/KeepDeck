import { invoke } from "@tauri-apps/api/core";
import type {
  GitCommitRange, GitComparison, GitLocalView, GitRangeChoice, GitReviewAccessAction, GitReviewAccessAnswer,
  GitReviewAction, GitReviewAnswer, GitReviewFailure, GitReviewRoundAction, GitReviewRoundPage, GitReviewRoundResult,
  GitReviewInputAction, GitReviewInputAnswer,
  ReviewRound,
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
  if (!(action?.kind === "reviews" || action?.kind === "discussions" || action?.kind === "discussionsAt" || action?.kind === "discussionPlaces" || action?.kind === "openDiscussions" || action?.kind === "discussedReviews" || action?.kind === "pastDrafts" || action?.kind === "discardDraft" || action?.kind === "deleteComment" ||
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

type RecordedRead =
  | { kind: "open"; version: string; current: ReviewRound; cursor?: string; attempt: number }
  | { kind: "compare"; version: string; selection: string; index: number; attempt: number };

async function recordedRead<T>(owner: string, key: string, query: RecordedRead, signal?: AbortSignal):
  Promise<GitReviewRoundResult<T>> {
  if (signal?.aborted) return { ok: false, error: "unavailable" };
  const cancel = () => {
    void invoke("cancel_recorded_review_read", { owner, key, attempt: query.attempt }).catch(() => {});
  };
  signal?.addEventListener("abort", cancel, { once: true });
  try {
    const value = await invoke<T>("review_recorded", { owner, key, query });
    return signal?.aborted ? { ok: false, error: "unavailable" } : { ok: true, value };
  } catch (reason) {
    return { ok: false, error: signal?.aborted ? "unavailable" : reviewFailure(reason) };
  } finally {
    signal?.removeEventListener("abort", cancel);
  }
}

export function openReviewRoundGit(owner: string, key: string, version: string, current: ReviewRound,
  attempt: number, cursor?: string, signal?: AbortSignal) {
  return recordedRead<GitReviewRoundPage>(owner, key, { kind: "open", version, current, cursor, attempt }, signal);
}

export function compareReviewRoundGit(owner: string, key: string, version: string, selection: string, index: number,
  attempt: number, signal: AbortSignal) {
  return recordedRead<GitComparison>(owner, key, { kind: "compare", version, selection, index, attempt }, signal);
}

export async function reviewRoundGit(owner: string, key: string, version: string, selection: string,
  snapshot: string, action: GitReviewRoundAction): Promise<GitReviewAnswer> {
  try {
    const value = await invoke<Omit<Extract<GitReviewAnswer, { ok: true }>, "ok">>("review_recorded", {
      owner, key, query: { kind: "review", version, selection, snapshot, action },
    });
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
