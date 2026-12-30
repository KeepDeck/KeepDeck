import { useState, useSyncExternalStore } from "react";
import type { WorkspaceRef } from "../domain/workspaceInstance";
import { reviewTaskOutcome, reviewTitle } from "../presentation/reviewNoticeWords";
import type { createReviewNotices } from "./reviewNotices";
import type { ReviewTaskAlert } from "./useReviewTasks";

type Alert = { title: string; message: string } | ReviewTaskAlert;

export function useAppAlerts(active: WorkspaceRef | null, visibility: ReturnType<typeof createReviewNotices>["visibility"]) {
  const [alerts, setAlerts] = useState<Alert[]>([]);
  const [alertSeq, setAlertSeq] = useState(0);
  const first = alerts[0] ?? null;
  // A task result can outlive the dialog and wait behind another alert.
  // Read the live selection only for the result on screen.
  const visible = useSyncExternalStore(visibility.subscribe, () =>
    !!first && "result" in first && first.result !== "revoked" &&
    active?.id === first.workspace.id && active.instance === first.workspace.instance &&
    visibility.current(first.selection));
  const error = first && "result" in first ? {
    title: reviewTitle(visible ? first.number : undefined),
    message: reviewTaskOutcome(first.result, visible ? first.task : undefined),
  } : first;

  const enqueue = (alert: Alert) => setAlerts(queue => [...queue, alert]);
  return {
    error,
    alertSeq,
    pushAlert: (title: string, message: string) => enqueue({ title, message }),
    pushReviewAlert: (alert: ReviewTaskAlert) => enqueue(alert),
    dismissAlert() {
      setAlerts(queue => queue.slice(1));
      setAlertSeq(n => n + 1);
    },
  };
}
