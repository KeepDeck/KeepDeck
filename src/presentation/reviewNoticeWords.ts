import type { GitName } from "../ipc/generated/gitOperations/GitName";

export function reviewTitle(number: number): string {
  return `Review ${number}`;
}

export const reviewUnavailable = "Open the original working directory in Git to view this review.";
export const reviewPublished = "New comments are available in KeepDeck.";

export function reviewMailBody(number: number): string {
  return reviewTitle(number) + " was published in KeepDeck.";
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

export function reviewTaskOutcome(result: keyof typeof reviewTaskIssue | "linked" | "unavailable" | "revoked", key?: string) {
  switch (result) {
    case "linked": return `Linked ${key} to the discussion.`;
    case "unavailable": return "The discussion link was saved, but the task is unavailable.";
    case "revoked": return "Review access changed. Check the board and discussion before trying again.";
    case "link": return `Could not confirm the link to ${key}. Check the discussion before retrying with that key.`;
    default: return reviewTaskIssue[result];
  }
}
