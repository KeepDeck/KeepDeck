import type { GitName } from "./generated/gitOperations/GitName";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export interface ReviewScope {
  owner: string;
  key: string;
}

export interface ReviewLink {
  review: string;
  publication: string;
}

export interface ReviewNotice extends ReviewLink {
  id: string;
  number: number;
  round?: number;
  /** The only discussion the link opens. */
  thread?: string;
  message?: string;
}

export interface ReviewChoice {
  thread: string;
  location: { path: GitName; side: "Before" | "After"; lines: { start: number; end: number } } | null;
}

export interface ReviewPost {
  id: string;
  body: string;
  /** Its author deleted it, and the body is empty. */
  deleted?: boolean;
  round: number;
}

export interface ReviewTask {
  task: string;
  uid: string;
  life: number;
}

export interface NoticeThread {
  tasks: string[];
  root: ReviewPost;
  quote: string | null;
  replies: ReviewPost[];
  next: number | null;
}

export const reviewNotices = {
  pending: ({ owner, key }: ReviewScope) =>
    invoke<ReviewNotice[]>("review_notices", { owner, key, action: { kind: "inbox" } }),
  received: ({ owner, key }: ReviewScope, { id, publication }: ReviewNotice, accepted: boolean) =>
    invoke<void>("review_notices", { owner, key, action: { kind: "receipt", id, publication, accepted } }),
  open: ({ owner, key }: ReviewScope, { review, publication }: ReviewLink) =>
    invoke<ReviewChoice[]>("review_notices", { owner, key, action: { kind: "threads", review, publication } }),
  thread: ({ owner, key }: ReviewScope, { review, publication }: ReviewLink, thread: string, after: number) =>
    invoke<NoticeThread>("review_notices", { owner, key, action: { kind: "thread", review, publication, thread, after } }),
  link: ({ owner, key }: ReviewScope, { review, publication }: ReviewLink, thread: string, { task, uid, life }: ReviewTask) =>
    invoke<void | { available: false }>("review_notices", { owner, key, action: { kind: "linkTask", review, publication, thread, task, uid, life } }),
  changed: (refresh: () => void) => listen("review-published", refresh),
};
