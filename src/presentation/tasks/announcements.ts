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
import type { HeldBoard, Landed } from "./boardView";
import { createdWords, movedWords, transferredWords, withdrawnWords, type TaskNotificationWords } from "./notificationWords";

/** One notification: the slot it takes, the task a click opens, how loud it
 * is and its words. */
export interface Announcement {
  slot: string;
  /** The task's key, or null for one about no single task. */
  taskId: string | null;
  weight: Weight;
  /** Its dot: amber for what is urgent, and for nothing else. */
  severity: NotificationSeverity;
  /** The pause between its banners, when it is not the board's own. */
  pause?: BannerPause;
  words: TaskNotificationWords;
}

const severityOf = (weight: Weight): NotificationSeverity => (weight === "urgent" ? "warning" : "info");

/** A plan is put on a board task by task: one banner says it. */
const CREATED_PAUSE_MS = 60_000;

/** The slot of what is said about task `uid` of workspace `workspaceId`'s
 * board: whatever the task is called, apart from every other board's, since
 * the notification center is the app's. History has a slot of its own: a
 * quiet line never takes the place of news not yet read. */
export function taskSlot(workspaceId: string, uid: string, weight: Weight): string {
  const slot = `tasks:${workspaceId}:${uid}`;
  return weight === "history" ? `${slot}:history` : slot;
}

/** What `landed` announces, on the board as it stands once it landed,
 * each team named as the deck names it. */
export function announcementsOf(landed: Landed, board: HeldBoard | null, teamName: (teamId: string) => string): Announcement[] {
  switch (landed.kind) {
    case "delta":
      return board === null ? [] : landed.delta.news.flatMap((news) => announced(landed.ws, news, board, teamName) ?? []);
    case "withdrawn":
      return landed.notices.map((notice) => ({
        slot: `tasks:${landed.ws}:withdrawn:${landed.life}:${notice.id}`,
        taskId: notice.tasks[0] ?? null,
        weight: "urgent",
        severity: severityOf("urgent"),
        words: withdrawnWords(notice),
      }));
    case "board":
    case "gone":
      return [];
  }
}

function announced(ws: string, { task: uid, by, what, weight }: News, board: HeldBoard, teamName: (teamId: string) => string): Announcement | null {
  const task = board.tasks[uid];
  if (task === undefined) return null;
  const { head, facts } = task;
  const about = { slot: taskSlot(ws, uid, weight), taskId: head.id, weight, severity: severityOf(weight) };
  const who = by.kind === "role" ? by.address : null;
  switch (what.kind) {
    case "created": {
      const source = facts.copiedFrom?.kind === "task" ? facts.copiedFrom.id : undefined;
      return { ...about, pause: { key: `tasks:${ws}:created`, ms: CREATED_PAUSE_MS }, words: createdWords(head, who, teamName(head.teamId), source) };
    }
    case "moved":
      return { ...about, words: movedWords(head, what.step, teamName(head.teamId)) };
    case "transferred":
      return { ...about, words: transferredWords(head, who, what.from, what.to) };
  }
}
