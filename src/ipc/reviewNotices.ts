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
}

export interface ReviewMessage {
  body: string;
  quote: string | null;
}

export const reviewNotices = {
  pending: ({ owner, key }: ReviewScope) =>
    invoke<ReviewNotice[]>("review_notices", { owner, key, action: { kind: "inbox" } }),
  received: ({ owner, key }: ReviewScope, { id, publication }: ReviewNotice, accepted: boolean) =>
    invoke<void>("review_notices", { owner, key, action: { kind: "receipt", id, publication, accepted } }),
  open: ({ owner, key }: ReviewScope, { review, publication }: ReviewLink) =>
    invoke<ReviewMessage[]>("review_notices", { owner, key, action: { kind: "open", review, publication } }),
  changed: (refresh: () => void) => listen("review-published", refresh),
};
