/**
 * What the board's notifications say of what lands on the page's channel
 * (`Landed`): the news a Delta brings — what happened, and how loud it is, is
 * the board's to say — and a change withdrawn after its caller heard it
 * taken. A Board announces nothing, since it is the board as it stands,
 * shown again.
 *
 * Lost by design: what a Delta the feed let go would have said, and what a
 * resync shows without saying. A history tail written over says its lines
 * again, so a move may be announced once more after a conflict.
 */
import type { BannerPause, NotificationSeverity } from "../../domain/notifications";
import type { News } from "../../ipc/generated/tasks/News";
import type { Weight } from "../../ipc/generated/tasks/Weight";
import { taskByKey, type HeldBoard, type Landed } from "./boardView";
import { newsWords, withdrawnWords, type TaskNotificationWords } from "./notificationWords";

/** One notification: the slot it takes, the task a click opens, how loud it
 * is and its words. */
export interface Announcement {
  slot: string;
  /** The task's key, or null for one about no single task. */
  taskId: string | null;
  weight: Weight;
  /** Amber for what is urgent, and for nothing else: seen where a line has
   * no status to show. */
  severity: NotificationSeverity;
  /** The pause between its banners, when it is not the board's own. */
  pause?: BannerPause;
  words: TaskNotificationWords;
}

const severityOf = (weight: Weight): NotificationSeverity => (weight === "urgent" ? "warning" : "info");

/** A plan is put on a board task by task: one banner says it. */
const CREATED_PAUSE_MS = 60_000;

/** The slot of what is said about task `uid` of project `projectId`'s
 * board: whatever the task is called, apart from every other board's, since
 * the notification center is the app's. History has a slot of its own: a
 * quiet line never takes the place of news not yet read. */
export function taskSlot(projectId: string, uid: string, weight: Weight): string {
  const slot = `tasks:${projectId}:${uid}`;
  return weight === "history" ? `${slot}:history` : slot;
}

/** What `landed` announces, on the board as it stands once it landed,
 * each team named as the deck names it. */
export function announcementsOf(landed: Landed, board: HeldBoard | null, teamName: (teamId: string | null) => string): Announcement[] {
  switch (landed.kind) {
    case "delta":
      return board === null ? [] : landed.delta.news.flatMap((news) => announced(landed.project, news, board, teamName) ?? []);
    case "withdrawn":
      return landed.notices.map((notice) => {
        const taskId = notice.tasks[0] ?? null;
        const task = board === null || taskId === null ? undefined : taskByKey(board, taskId);
        return {
          slot: `tasks:${landed.project}:withdrawn:${landed.life}:${notice.id}`,
          taskId,
          weight: "urgent",
          severity: severityOf("urgent"),
          words: withdrawnWords(notice, task === undefined ? null : teamName(task.head.teamId), teamName),
        };
      });
    case "board":
    case "gone":
      return [];
  }
}

function announced(project: string, news: News, board: HeldBoard, teamName: (teamId: string | null) => string): Announcement | null {
  const { task: uid, what, weight } = news;
  const task = board.tasks[uid];
  if (task === undefined) return null;
  const { head, facts } = task;
  const source = facts.copiedFrom?.kind === "task" ? facts.copiedFrom.id : undefined;
  return {
    slot: taskSlot(project, uid, weight),
    taskId: head.id,
    weight,
    severity: severityOf(weight),
    ...(what.kind === "created" && { pause: { key: `tasks:${project}:created`, ms: CREATED_PAUSE_MS } }),
    words: newsWords(head, news, teamName(head.teamId), source, teamName),
  };
}
