import type { GitReviewFailure, ReviewReceipt } from "@keepdeck/plugin-api";

export const reviewErrors: Record<GitReviewFailure, string> = {
  quotaExceeded: "Review storage is full. Check storage limits in Settings.",
  denied: "Access expired. Reopen the diff and check the review before retrying.",
  conflict: "The code or review changed. Refresh before continuing.",
  missing: "This review is no longer available.",
  invalid: "Check the selected lines and message.",
  unavailable: "Couldn’t confirm the result. Refresh to check the review.",
};

export const reviewDeliveryStatus: Record<ReviewReceipt["status"], string> = {
  pending: "Pending",
  stopped: "Agent stopped",
  refused: "Declined",
  delivered: "Delivered to inbox",
};
