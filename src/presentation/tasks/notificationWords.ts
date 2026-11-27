/**
 * What the notification center says about the board: a task put on it by
 * an agent, and a task's move along the ladder. The words for a status
 * live here, beside STATUS_LABEL, so a new rung gets its words in one
 * place; the producer (app/tasks/producers) only delivers them.
 */
import type { NotificationSeverity } from "../../domain/notifications";
import { TASK_STATUSES, isOpen, type Task, type TaskStatus } from "../../domain/tasks";
import type { Notice } from "../../ipc/generated/tasks/Notice";
import { refusalWords } from "./refusalWords";

export interface TaskNotificationWords {
  title: string;
  body: string;
  severity: NotificationSeverity;
}

/** A task an agent put on the board — parked, if it went to the backlog,
 * so the center says it is not one to take. `by` is the role, or null for
 * an agent with none. */
export function createdWords(
  task: Pick<Task, "id" | "title" | "status">,
  by: string | null,
  team: string,
  /** The task this one is a copy of, when it is one. */
  copiedFrom?: string,
): TaskNotificationWords {
  const who = by ?? "an agent";
  const what = copiedFrom === undefined ? "a task" : `a copy of ${copiedFrom}`;
  return {
    title: task.status === "backlog" ? `${who} parked ${what} in ${team}'s backlog` : `${who} put ${what} on ${team}'s board`,
    body: `${task.id} · ${task.title}`,
    severity: "info",
  };
}

/** A task an agent handed from one team to another — the board it is on
 * now is `to`'s, in its pool. */
export function transferredWords(
  task: Pick<Task, "id" | "title">,
  by: string | null,
  from: string,
  to: string,
): TaskNotificationWords {
  return {
    title: `${by ?? "an agent"} moved ${task.id} from ${from} to ${to}`,
    body: `${task.title} · unassigned · ${to}`,
    severity: "info",
  };
}

/** A change withdrawn after its caller heard it taken: the board read
 * itself again, and the change no longer passed — what it was about, and
 * why. */
export function withdrawnWords(notice: Pick<Notice, "tasks" | "refusal">): TaskNotificationWords {
  const about = notice.tasks.length === 0 ? "the board" : notice.tasks.join(", ");
  return {
    title: `A change to ${about} was withdrawn`,
    body: refusalWords(notice.refusal),
    severity: "warning",
  };
}

/** A task's move, from `from` to where it stands now. */
export function movedWords(
  task: Pick<Task, "id" | "title" | "status" | "assignee">,
  from: TaskStatus,
  team: string,
): TaskNotificationWords {
  return movedWordsIn(task, from, team, TASK_STATUSES.filter(isOpen));
}

/** A task's move, from `from` to where it stands now, on a board whose
 * open statuses are `open`. */
export function movedWordsIn(
  task: Pick<Task, "id" | "title" | "status" | "assignee">,
  from: TaskStatus,
  team: string,
  open: readonly TaskStatus[],
): TaskNotificationWords {
  return {
    title: moveTitle(task.id, from, task.status, open.includes(from)),
    body: `${task.title} · ${task.assignee ?? "unassigned"} · ${team}`,
    severity: task.status === "blocked" ? "warning" : "info",
  };
}

/** The title of a move to `to` from `from`, which was `wasOpen` or not. */
function moveTitle(id: string, from: TaskStatus, to: TaskStatus, wasOpen: boolean): string {
  switch (to) {
    case "backlog":
      return wasOpen ? `${id} moved to the backlog` : `${id} reopened into the backlog`;
    case "todo":
      // Reopened only what was closed; work sent back is back in the queue.
      if (!wasOpen) return `${id} reopened`;
      return from === "backlog" ? `${id} is ready to start` : `${id} is back in the queue`;
    case "in-progress":
      // From the ladder's start — waiting, or parked — it started; from
      // anywhere further on, it came back.
      return from === "todo" || from === "backlog" ? `${id} started` : `${id} back in progress`;
    case "blocked":
      return `${id} is blocked`;
    case "review":
      return `${id} is ready for review`;
    case "done":
      return `${id} accepted`;
    case "cancelled":
      return `${id} cancelled`;
  }
}
