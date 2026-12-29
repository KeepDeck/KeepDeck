import { useLayoutEffect, useRef, useState } from "react";
import type { Workspace } from "../domain/deck";
import type { TaskFocus } from "../presentation/tasks/dialogState";
import { heldBoard, taskByKey } from "../presentation/tasks/boardView";
import { reviewTaskOutcome, reviewTitle } from "../presentation/reviewNoticeWords";
import { mintTaskUid } from "./ids";
import type { ReviewDestination } from "./reviewNotices";
import { personIntent } from "./tasks/personIntent";
import type { BoardAccess } from "./tasks/useBoardDialog";
import { useHeldBoard } from "./tasks/useHeldBoard";
import { useOneSend } from "./tasks/useOneSend";

export interface TaskDoors {
  workspace: Workspace;
  tasks: BoardAccess;
  onOpenTask(focus: TaskFocus): void;
  pushAlert(title: string, message: string): void;
}

export function useReviewTasks(
  { workspace, tasks, onOpenTask, pushAlert }: TaskDoors, review: ReviewDestination,
  thread: string, linked: readonly string[], deny: (value: true) => void,
) {
  const board = useHeldBoard(tasks.feed, workspace.id);
  const [added, setAdded] = useState<string[]>([]);
  const [unavailable, setUnavailable] = useState<string[]>([]);
  const [key, setKey] = useState("");
  const [retry, setRetry] = useState<{ uid: string; life: number } | null>(null);
  const [title, setTitle] = useState("");
  const [issue, setIssue] = useState<"create" | "link" | "uncertain" | null>(null);
  const { sending, send } = useOneSend();
  const here = useRef(true);
  useLayoutEffect(() => {
    here.current = true;
    void tasks.open();
    return () => { here.current = false; };
  }, [tasks]);

  const current = () => here.current && review.current();
  const uids = [...new Set([...linked, ...added])];
  const life = tasks.feed.view(workspace.id)?.life;
  const found = board && taskByKey(board, key.trim())?.head;
  const candidate = retry && (retry.uid !== found?.uid || retry.life !== life) ? null : found;
  const canLink = candidate && !uids.includes(candidate.uid);

  // Once Tasks has received the intent, closing the dialog cannot cancel it.
  // Keep the result visible without disclosing task data after revocation.
  function notify(result: Parameters<typeof reviewTaskOutcome>[0], task?: string) {
    pushAlert(reviewTitle(review.number), reviewTaskOutcome(review.current() ? result : "revoked", task));
  }

  function createIssue(reason: "uncertain" | "create") {
    if (!current()) return notify(reason);
    if (reason === "uncertain") setTitle("");
    setIssue(reason);
  }

  async function link(task: string, uid: string) {
    if (!review.current() || life === undefined) return notify("revoked");
    const result = await review.link(thread, { task, uid, life });
    if (!review.current()) return notify("revoked");
    if (!result) {
      const page = await review.thread(thread, 0);
      if (!page || !review.current()) {
        if (here.current) deny(true);
        return notify("revoked");
      }
      // A lost receipt may hide a committed link. Only this UID confirms it.
      if (!page.tasks.includes(uid)) {
        if (!here.current) return notify("link", task);
        setRetry({ uid, life });
        return setIssue("link");
      }
    }
    if (!here.current) return notify(result === "unavailable" ? "unavailable" : "linked", task);
    if (result === "unavailable") setUnavailable(previous => [...previous, uid]);
    setAdded(previous => [...previous, uid]);
    setIssue(null);
    setRetry(null);
    setKey("");
  }

  return {
    available: !!board,
    linked: uids.map(uid => unavailable.includes(uid) ? undefined : board?.tasks[uid]?.head),
    open(uid: string) {
      const now = heldBoard(tasks.feed.view(workspace.id))?.tasks[uid]?.head;
      if (current() && !unavailable.includes(uid) && now?.uid === uid) onOpenTask({ workspaceId: workspace.id, taskId: now.id, expanded: true });
    },
    sending, issue, title, setTitle, key,
    setKey(value: string) {
      setRetry(null);
      setKey(value);
    },
    candidate, canLink,
    attach: () => send(async () => {
      if (canLink && candidate) await link(candidate.id, candidate.uid);
    }),
    create: () => send(async () => {
      const name = title.trim();
      if (!name || !current() || life === undefined) return;
      // Refresh permission before submitting a separate, ordinary board intent.
      const page = await review.thread(thread, 0);
      if (!current()) return;
      if (!page) return deny(true);
      const uid = mintTaskUid();
      const answer = await personIntent(tasks, workspace,
        { kind: "create", task: { title: name }, uid }, { life, uid: null });
      if (answer.kind !== "applied") {
        return createIssue(answer.kind === "unanswered" ? "uncertain" : "create");
      }
      const made = answer.tasks.find(item => item.task.uid === uid);
      if (!made) return createIssue("uncertain");
      if (current()) {
        setTitle("");
        setRetry({ uid, life });
        setKey(made.task.id);
      }
      if (answer.unsaved) return createIssue("uncertain");
      await link(made.task.id, uid);
    }),
  };
}
