/**
 * A store root's claim refused, in words — one home for every store that
 * claims a root (the task board, the artifact store), each naming itself.
 */
import type { ClaimRefused } from "../ipc/generated/shell/ClaimRefused";

/** Why `subject` ("the task board") could not be owned: another KeepDeck
 * process holds it, or a step failed — its place and the system's words
 * after it. */
export function claimRefusalWords(subject: string, refusal: ClaimRefused): string {
  switch (refusal.kind) {
    case "held":
      return `${subject} is owned by another KeepDeck process`;
    case "failed":
      switch (refusal.step) {
        case "make-root":
          return `creating ${subject}'s folder failed: ${refusal.detail}`;
        case "open-lock":
          return `opening ${subject}'s lock failed: ${refusal.detail}`;
        case "lock":
          return `claiming ${subject} failed: ${refusal.detail}`;
      }
  }
}
