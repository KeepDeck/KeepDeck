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
