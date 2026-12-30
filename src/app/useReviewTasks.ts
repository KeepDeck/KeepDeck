import { useLayoutEffect, useRef, useState } from "react";
import type { Workspace } from "../domain/deck";
import type { TaskFocus } from "../presentation/tasks/dialogState";
import type { ReviewTask } from "../ipc/reviewNotices";
import { heldBoard, taskByKey, type BoardView } from "../presentation/tasks/boardView";
import type { ReviewTaskResult } from "../presentation/reviewNoticeWords";
import { mintTaskUid } from "./ids";
import type { ReviewDestination } from "./reviewNotices";
import { personIntent } from "./tasks/personIntent";
import type { BoardAccess } from "./tasks/useBoardDialog";
import { useHeldBoard } from "./tasks/useHeldBoard";
import { useOneSend } from "./tasks/useOneSend";

export interface ReviewTaskAlert extends Pick<ReviewDestination, "selection" | "workspace" | "number"> {
  result: ReviewTaskResult;
  task?: string;
}

export interface TaskDoors {
  workspace: Workspace;
  tasks: BoardAccess;
  onOpenTask(focus: TaskFocus): void;
  pushAlert(alert: ReviewTaskAlert): void;
}

type AddedTask = ReviewTask & { available: boolean };

function linkedHead(view: BoardView | null, uid: string, added?: AddedTask) {
  const head = heldBoard(view)?.tasks[uid]?.head;
  if (head?.uid !== uid) return undefined;
  if (added && (!added.available || added.life !== view?.life || added.task !== head.id)) return undefined;
  return head;
}

export function useReviewTasks(
  { workspace, tasks, onOpenTask, pushAlert }: TaskDoors, review: ReviewDestination,
  thread: string, linked: readonly string[], deny: (value: true) => void,
) {
  const board = useHeldBoard(tasks.feed, workspace.id);
  const [added, setAdded] = useState<Map<string, AddedTask>>(() => new Map());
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

  // A failed post-write read and a removal both withhold the link.
  // A new feed observation can prompt a read, but cannot prove freshness
  // on its own: a queued board may still predate the removal.
  useLayoutEffect(() => {
    const pending = [...added.values()].filter(item => !item.available);
    if (!pending.length) return;
    return tasks.feed.listen(event => {
      if (event.ws !== workspace.id || (event.kind !== "board" && event.kind !== "delta") || !review.current()) return;
      const fresh = tasks.feed.view(workspace.id);
      if (!fresh) return;
      for (const item of pending) {
        const { uid, task, life } = item;
        if (fresh.life !== life || linkedHead(fresh, uid)?.id !== task) continue;
        void tasks.doors.task(workspace.id, task, { kind: "details" }).then(row => {
          if (!here.current || !review.current() || tasks.feed.view(workspace.id) !== fresh
            || row.life !== life || row.version < fresh.version || row.answer.kind !== "details"
            || row.answer.task.uid !== uid || row.answer.task.id !== task) return;
          setAdded(previous => previous.get(uid) === item
            ? new Map(previous).set(uid, { ...item, available: true }) : previous);
        }, () => { /* Keep the link withheld until another board update. */ });
      }
    });
  }, [added, review, tasks, workspace.id]);

  const current = () => here.current && review.current();
  const uids = [...new Set([...linked, ...added.keys()])];
  const view = tasks.feed.view(workspace.id);
  const life = view?.life;
  const found = board && taskByKey(board, key.trim())?.head;
  const candidate = retry && (retry.uid !== found?.uid || retry.life !== life) ? null : found;
  const canLink = candidate && !uids.includes(candidate.uid);

  // Once Tasks has received the intent, closing the dialog cannot cancel it.
  // Keep the result visible without disclosing task data after revocation.
  function notify(result: ReviewTaskResult, task?: string) {
    const { selection, number, workspace: { id, instance } } = review;
    const origin = { selection, number, workspace: { id, instance } };
    pushAlert(review.current() && result !== "revoked" ? { ...origin, result, task } : { ...origin, result: "revoked" });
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
    setAdded(previous => new Map(previous).set(uid, { task, uid, life, available: result !== "unavailable" }));
    setIssue(null);
    setRetry(null);
    setKey("");
  }

  return {
    available: !!board,
    linked: uids.map(uid => linkedHead(view, uid, added.get(uid))),
    open(uid: string) {
      const now = linkedHead(tasks.feed.view(workspace.id), uid, added.get(uid));
      if (current() && now) onOpenTask({ workspaceId: workspace.id, taskId: now.id, expanded: true });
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
