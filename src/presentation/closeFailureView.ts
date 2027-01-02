import type { CloseFailure } from "../ipc/generated/lifecycle/CloseFailure";
import type { CloseGitFailure } from "../ipc/generated/lifecycle/CloseGitFailure";
import type { CloseGitReason } from "../ipc/generated/lifecycle/CloseGitReason";
import type { IntentOutcome } from "../domain/lifecycle";
import { intentOutcomeText } from "./lifecycleWords";

export const CLOSE_FAILURE_ACTS = {
  retry: "Retry",
  keep: "Keep the rest and finish",
} as const;

export interface CloseFailureView {
  title: string;
  /** What is left, one line each: where it is, and why it stayed. */
  lines: string[];
  /** What the person can do about it, or what happens without them. */
  note: string;
  /** Why their last choice did not go ahead. */
  refusal: string | null;
}

type Code = Extract<CloseGitReason, { kind: "refused" }>["code"];

const REFUSED: Record<Code, string> = {
  Busy: "Another Git operation is using it.",
  PathUnresolved: "Its path could not be resolved.",
  Dirty: "It has uncommitted changes.",
  Stale: "It changed since it was checked.",
  Unsupported: "Git’s setup here is not one KeepDeck can delete safely.",
  Unavailable: "Git could not read it.",
  Main: "It is the repository’s main worktree.",
  Locked: "It is locked.",
  InvalidDestination: "Its folder is not a valid place for a worktree.",
  InvalidName: "Its name is not a valid Git name.",
  Occupied: "Something else is using it.",
  Exists: "Something already stands in its place.",
  ExternalFilter: "Git runs an external filter here, which KeepDeck will not run.",
};

function reasonWords(reason: CloseGitReason): string {
  switch (reason.kind) {
    case "refused":
      return REFUSED[reason.code];
    case "partial":
      return "Deleting it stopped partway.";
    case "unknown":
      return "KeepDeck doesn’t know why it is left.";
  }
}

function leftLine(left: CloseGitFailure): string {
  const what = left.kind === "checkout" ? `Worktree ${left.path}` : `Branch ${left.name} in ${left.repo}`;
  return `${what}: ${reasonWords(left.reason)}`;
}

export function closeFailureView(
  { name, canResolve, failures }: CloseFailure,
  refused: Exclude<IntentOutcome, { kind: "accepted" }> | null,
): CloseFailureView {
  return {
    title: name === null ? "A closed project wasn’t fully cleaned up" : `“${name}” wasn’t fully cleaned up`,
    lines: failures.map(leftLine),
    note: canResolve
      ? "Keeping them leaves these worktrees and branches on disk. What was already deleted stays deleted."
      : "KeepDeck will try again at its next launch.",
    refusal: refused && intentOutcomeText(refused),
  };
}
