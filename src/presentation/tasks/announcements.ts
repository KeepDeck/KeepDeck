/**
 * What the board's notifications say of what lands on the page's channel
 * (`Landed`): a task an agent put on the board, a task's move along the
 * ladder, a task an agent handed to another team, and a change withdrawn
 * after its caller heard it taken. The person's own creations and handovers
 * are left out: they made them in front of the board. A Board announces
 * nothing, since it is the board as it stands, shown again.
 *
 * The person is told apart by the name the board signs them with
 * (`facts.person`): the board's records hold names, not kinds, so a role
 * spelled the same would be taken for them.
 *
 * One handover is one line: an epic handed over takes its tasks along, and
 * they are said with it, as the named task alone was before.
 *
 * Lost by design: what a Delta the feed let go would have said, and what a
 * resync shows without saying. A history tail written over says its lines
 * again, so a move may be announced once more after a conflict.
 */
import type { Delta } from "../../ipc/generated/tasks/Delta";
import type { TaskLogEntry } from "../../ipc/generated/tasks/TaskLogEntry";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import { taskByKey, type HeldBoard, type Landed } from "./boardView";
import { createdWords, movedWordsIn, transferredWords, withdrawnWords, type TaskNotificationWords } from "./notificationWords";

/** One notification: the slot it takes — one per task, whatever it is
 * called — the task a click opens, and its words. */
export interface Announcement {
  slot: string;
  /** The task's key, or null for one about no single task. */
  taskId: string | null;
  words: TaskNotificationWords;
}

/** The slot of what is said about task `uid` of workspace `workspaceId`'s
 * board: one per task whatever it is called, apart from every other
 * board's, since the notification center is the app's. */
export function taskSlot(workspaceId: string, uid: string): string {
  return `tasks:${workspaceId}:${uid}`;
}

/** What `landed` announces, on the board as it stands once it landed,
 * each team named as the deck names it. */
export function announcementsOf(landed: Landed, board: HeldBoard | null, teamName: (teamId: string) => string): Announcement[] {
  switch (landed.kind) {
    case "delta":
      return board === null ? [] : deltaAnnouncements(landed.ws, landed.delta, board, teamName);
    case "withdrawn":
      return landed.notices.map((notice) => ({
        slot: `tasks:${landed.ws}:withdrawn:${landed.life}:${notice.id}`,
        taskId: notice.tasks[0] ?? null,
        words: withdrawnWords(notice),
      }));
    case "board":
    case "gone":
      return [];
  }
}

function deltaAnnouncements(ws: string, delta: Delta, board: HeldBoard, teamName: (teamId: string) => string): Announcement[] {
  const { person, open } = board.facts;
  const about = (task: TaskView, words: TaskNotificationWords): Announcement => ({ slot: taskSlot(ws, task.head.uid), taskId: task.head.id, words });
  const born = new Set(delta.born.map((task) => task.head.uid));
  const handedOver = new Set(delta.log.filter((tail) => lastOf(tail.entries, "transferred")).map((tail) => tail.task));
  const made = delta.born
    .filter((task) => task.head.author !== person)
    .map((task) => {
      const source = task.facts.copiedFrom?.kind === "task" ? task.facts.copiedFrom.id : undefined;
      return about(task, createdWords(task.head, task.head.author, teamName(task.head.teamId), source));
    });
  const moved = delta.log.flatMap((tail) => {
    const task = board.tasks[tail.task];
    if (!task || born.has(tail.task)) return [];
    const team = teamName(task.head.teamId);
    const handed = lastOf(tail.entries, "transferred");
    if (handed) {
      const epic = task.facts.epic === null ? undefined : taskByKey(board, task.facts.epic);
      const carried = epic !== undefined && handedOver.has(epic.head.uid);
      return handed.from === person || carried ? [] : [about(task, transferredWords(task.head, handed.from, handed.was ?? "—", handed.now ?? team))];
    }
    const step = lastOf(tail.entries, "status");
    // The status it left, as the board names its statuses.
    const from = board.facts.statuses.find((status) => status === step?.was);
    return from === undefined ? [] : [about(task, movedWordsIn(task.head, from, team, open))];
  });
  return [...made, ...moved];
}

/** The last of `entries` that changed `field`. */
function lastOf(entries: readonly TaskLogEntry[], field: TaskLogEntry["field"]): TaskLogEntry | undefined {
  return [...entries].reverse().find((entry) => entry.field === field);
}
