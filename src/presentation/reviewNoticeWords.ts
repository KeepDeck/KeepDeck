export function reviewTitle(number: number): string {
  return `Review ${number}`;
}

export const reviewUnavailable = "Open the original working directory in Git to view this review.";
export const reviewPublished = "New comments are available in KeepDeck.";

export function reviewMailBody(number: number): string {
  return reviewTitle(number) + " was published in KeepDeck.";
}

export function publishedReview(messages: readonly { body: string; quote: string | null }[]): string {
  const comments = messages.map(({ body, quote }) => quote
    ? `${quote.split("\n").map(line => `> ${line}`).join("\n")}\n${body}`
    : body);
  return ["Published comments from the original snapshot. The current files may differ.", ...comments].join("\n\n");
}
