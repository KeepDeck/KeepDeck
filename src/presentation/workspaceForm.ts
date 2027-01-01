import { baseName } from "../domain/deck";
import type { IntentOutcome } from "../domain/lifecycle";
import { intentOutcomeText } from "./lifecycleWords";

export function workspaceFormStart(chosenDir: string | null) {
  return chosenDir === null
    ? { name: "", folders: [], leave: "Cancel", className: "workspace-form form" }
    : {
        name: baseName(chosenDir),
        folders: [chosenDir],
        leave: "Back",
        className: "workspace-form form form--confirm",
      };
}

export type WorkspaceCreationState =
  | { kind: "editing"; outcome?: IntentOutcome }
  | ({ kind: "waiting"; outcome?: IntentOutcome } & WorkspaceCreationProgress);

type WorkspaceCreationProgress =
  | { phase: "creating" | "confirming"; failedRevision: null }
  | { phase: "saving"; failedRevision: number | null };

export function workspaceCreationProgress(
  revision: number | null,
  savedRevision: number | null,
  failedRevision: number | null,
): WorkspaceCreationProgress {
  if (revision === null) return { phase: "creating", failedRevision: null };
  if (savedRevision !== null && savedRevision >= revision) return { phase: "confirming", failedRevision: null };
  return {
    phase: "saving",
    failedRevision: failedRevision !== null && failedRevision >= revision ? failedRevision : null,
  };
}

const workspaceProgressText = {
  creating: "Creating project…",
  saving: "Waiting for the project to save…",
  confirming: "Waiting for confirmation…",
};

export const PROJECT_FOLDERS_FIELD_WORDS = {
  label: "Project folders · Optional",
  emptyHint: "You can add folders when you create a team.",
  hint: "Teams can start in these folders or their Git worktrees.",
} as const;

export function workspaceFormView(state: WorkspaceCreationState, name: string) {
  const waiting = state.kind === "waiting";
  const retrySave = waiting && state.failedRevision !== null;
  return {
    waiting,
    retrySave,
    canCreate: !waiting && name.trim() !== "",
    error: retrySave
      ? "Could not save the project. Retry saving."
      : state.outcome ? intentOutcomeText(state.outcome) : null,
    status: !waiting || state.outcome || retrySave
      ? null
      : workspaceProgressText[state.phase],
  };
}
