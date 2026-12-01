/**
 * The artifacts dialog's sentences that do not ride on a view model's
 * arm — one home, so the dialog only places them — and the words for why
 * the artifacts did not go on.
 */
import type { ArtifactsEnabling } from "../../ipc/generated/artifacts/ArtifactsEnabling";
import type { ListenStep } from "../../ipc/generated/shell/ListenStep";
import { claimRefusalWords } from "../claimWords";

/** Why the artifacts did not go on, as the toggle and the dialog say it. */
export function artifactsEnablingWords(refused: ArtifactsEnabling): string {
  switch (refused.kind) {
    case "no-root":
      return "there is no KeepDeck home to keep the artifact store in";
    case "claim":
      return claimRefusalWords("the artifact store", refused.refusal);
    case "listen":
      return `the artifacts display server could not ${listenStepWords(refused.step)}: ${refused.detail}`;
    case "tick":
      return `the artifacts display server's keepalive did not start: ${refused.detail}`;
  }
}

/** What standing a listener up was doing when it failed. */
function listenStepWords(step: ListenStep): string {
  switch (step) {
    case "bind":
      return "take a port";
    case "nonblocking":
      return "make its port answer without waiting";
    case "wake":
      return "make its stop signal";
    case "accept":
      return "start taking connections";
  }
}

/** Under an open row whose versions are still being read. */
export const HISTORY_LOADING = "Loading…";

/** Under an open row whose read came back empty. */
export const HISTORY_GONE = "No versions — the artifact went while this opened";

/** The delete confirm's question: what goes, said before it goes. */
export function deleteQuestion(title: string): string {
  return `Delete "${title}"? Every version goes, its open pages say goodbye, and the id stops resolving`;
}
