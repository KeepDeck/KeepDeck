/**
 * The task board's notification producer: what lands on the page's channel
 * from the boards' machines, told as the board's notifications. What is
 * said, and of what, is presentation's (`announcementsOf`); this carries
 * it to the notification center, each on its workspace's lifetime, in its
 * task's slot — a task that flaps holds one line of news in the center, and
 * one of history, not a column.
 */
import { teamsOf, type Workspace } from "../../domain/deck";
import { announcementsOf } from "../../presentation/tasks/announcements";
import type { HeldBoard, Landed } from "../../presentation/tasks/boardView";
import { teamNameIn } from "../../presentation/tasks/words";
import { notify } from "../notificationCenter";

export interface TaskProducerDeps {
  workspaces(): readonly Workspace[];
}

/** Tell what `landed` announces, on `board` as it stands once it landed. */
export function announceLanded(landed: Landed, board: HeldBoard | null, deps: TaskProducerDeps): void {
  const workspace = deps.workspaces().find((candidate) => candidate.id === landed.ws);
  // No workspace, no board to open on a click: say nothing.
  if (!workspace) return;
  const teamName = (teamId: string | null) => teamNameIn(teamsOf(workspace), teamId);
  for (const announcement of announcementsOf(landed, board, teamName)) {
    notify({
      ...announcement.words.banner,
      task: announcement.words.line,
      severity: announcement.severity,
      weight: announcement.weight,
      ...(announcement.pause && { pause: announcement.pause }),
      source: { type: "tasks", workspace: { id: workspace.id, instance: workspace.instance }, taskId: announcement.taskId },
      tag: announcement.slot,
    });
  }
}
