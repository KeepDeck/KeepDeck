import { baseName } from "../domain/deck";
import type { IntentOutcome } from "../domain/lifecycle";
import { intentOutcomeText } from "./lifecycleWords";

export function workspaceFormStart(chosenDir: string | null) {
  return chosenDir === null
    ? { name: "", leave: "Cancel", className: "workspace-form form" }
    : {
        name: baseName(chosenDir),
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

/** What the form's one action reads: short, the long words are the status. */
const workspaceActionText = {
  create: "Create project",
  creating: "Creating…",
  saving: "Saving…",
  confirming: "Confirming…",
  retry: "Retry save",
};

export function workspaceFormView(state: WorkspaceCreationState, name: string) {
  const waiting = state.kind === "waiting";
  const retrySave = waiting && state.failedRevision !== null;
  const phase = !waiting || state.outcome || retrySave ? null : state.phase;
  return {
    waiting,
    retrySave,
    canCreate: !waiting && name.trim() !== "",
    error: retrySave
      ? "Could not save the project. Retry saving."
      : state.outcome ? intentOutcomeText(state.outcome) : null,
    status: phase && workspaceProgressText[phase],
    actionLabel: workspaceActionText[retrySave ? "retry" : (phase ?? "create")],
    /** Every label the action can read, for sizing it to the widest. */
    actionLabels: Object.values(workspaceActionText),
  };
}
