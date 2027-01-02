import type { GitName } from "../ipc/generated/gitOperations/GitName";
import type { ReviewNotice } from "../ipc/reviewNotices";

export function reviewTitle(number: number | undefined): string {
  return number === undefined ? "Review" : `Review ${number}`;
}

export const reviewUnavailable = "Open the original working directory in Git to view this review.";
export const reviewPublished = "New comments are available in KeepDeck.";

export function reviewMailBody({ number, round, thread, message }: Pick<ReviewNotice, "number" | "round" | "thread" | "message">): string {
  const title = reviewTitle(number);
  const intro = round === undefined
    ? `${title} was published in KeepDeck.`
    : thread === undefined ? `Open ${title}, round ${round}, in KeepDeck.`
      : `You are asked about one discussion in ${title}, round ${round}, in KeepDeck. The link opens only that discussion. ` +
        "Your published reply there is visible to everyone who can read the review.";
  return message === undefined ? intro : `${intro}

Message from the sender

${message}`;
}

export function reviewLocation(path: GitName, side: string, lines: { start: number; end: number }) {
  const name = typeof path === "string" ? path : path.bytes.map(b => "\\x" + b.toString(16).padStart(2, "0")).join("");
  const range = lines.start + 1 === lines.end ? "line " + lines.end : "lines " + (lines.start + 1) + "–" + lines.end;
  return [name, side, range].join(" · ");
}

export const reviewTaskIssue = {
  create: "Could not create the task. Check the title and try again.",
  link: "Could not confirm the link. Retry with the existing task key.",
  uncertain: "Check the board before creating another task. The save was not confirmed.",
};

export type ReviewTaskResult = keyof typeof reviewTaskIssue | "linked" | "unavailable" | "revoked";

export function reviewTaskOutcome(result: ReviewTaskResult, key?: string) {
  switch (result) {
    case "linked": return key ? `Linked ${key} to the discussion.` : "The task was linked to the discussion.";
    case "unavailable": return "The discussion link was saved, but the task is unavailable.";
    case "revoked": return "Review access changed. Check the board and discussion before trying again.";
    case "link": return key ? `Could not confirm the link to ${key}. Check the discussion before retrying with that key.` : reviewTaskIssue.link;
    default: return reviewTaskIssue[result];
  }
}
