import { useLayoutEffect, useRef, useState } from "react";
import type { ApplicationController, NewWorkspaceDraft } from "./applicationController";
import type { IntentOutcome } from "../domain/lifecycle";
import { workspaceCreationProgress, type WorkspaceCreationState } from "../presentation/workspaceForm";
import type { AppRuntime } from "./runtime";

export type WorkspaceCreate = ApplicationController["createWorkspace"];
export type WorkspaceSave = Pick<AppRuntime["deckPersistence"],
  "getSnapshot" | "subscribe" | "savedRevision" | "subscribeSaved" | "retrySave">;

const UNKNOWN_ANSWER: IntentOutcome = { kind: "unanswered", reply: { kind: "unknown" } };

/** Observe a single submission for as long as its form is open. */
export function useWorkspaceCreation(create: WorkspaceCreate, save: WorkspaceSave, onCreated: () => void) {
  const [state, setState] = useState<WorkspaceCreationState>({ kind: "editing" });
  const current = useRef<{ stop(): void; retry(): void } | null>(null);

  useLayoutEffect(() => () => current.current?.stop(), []);

  function submit(draft: NewWorkspaceDraft) {
    if (current.current) return;
    const observation = new AbortController();
    let revision: number | null = null;
    let outcome: IntentOutcome | undefined;
    const progress = () => workspaceCreationProgress(revision, save.savedRevision(), save.getSnapshot().failedRevision);
    const showWaiting = () => {
      if (observation.signal.aborted) return;
      setState({ kind: "waiting", ...progress(), outcome });
    };
    const unsubscribe = save.subscribe(showWaiting);
    const unsubscribeSaved = save.subscribeSaved(showWaiting);
    const stop = () => {
      observation.abort();
      unsubscribe();
      unsubscribeSaved();
      current.current = null;
    };
    current.current = {
      stop,
      retry() {
        const { failedRevision } = progress();
        if (failedRevision !== null) save.retrySave(failedRevision);
      },
    };
    showWaiting();
    void create(draft, {
      signal: observation.signal,
      applied(receipt) {
        revision = receipt.revision;
        showWaiting();
      },
    }).catch(() => UNKNOWN_ANSWER).then((answer) => {
      if (observation.signal.aborted) return;
      if (answer.kind === "accepted") {
        stop();
        onCreated();
        return;
      }
      if (revision === null && (answer.kind === "refused" || answer.reply.kind === "unavailable")) {
        stop();
        setState({ kind: "editing", outcome: answer });
        return;
      }
      outcome = answer;
      showWaiting();
    });
  }

  return {
    state,
    submit,
    retry: () => current.current?.retry(),
    stop: () => current.current?.stop(),
  };
}
