import type { GitReviewFailure, ReviewAnchor, ReviewMessage, ReviewRound } from "./gitReview.ts";

type LineInput = {
  kind: "line";
  file: string;
  side: ReviewAnchor["side"];
  first: number;
  end: number;
  origin: number;
};

export type GitReviewInput = {
  id: string;
  snapshot: string;
  round: ReviewRound | null;
  placement: LineInput | { kind: "reply"; threadId: string };
  edit: { message: ReviewMessage; version: number } | null;
  body: string;
  path: string;
  quote: string;
};

/** A mutation supplies the latest revision for this checkout from a successful read or write. */
export type GitReviewInputAction =
  | { kind: "privateInputs" }
  | { kind: "rememberInput"; revision: string; input: GitReviewInput }
  | { kind: "discardInput"; revision: string; id: string };

export type GitReviewInputAnswer =
  | { ok: true; kind: "privateInputs"; items: GitReviewInput[]; revision: string }
  | { ok: true; kind: "inputChanged"; revision: string }
  | { ok: false; error: GitReviewFailure };
