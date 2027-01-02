/**
 * The task board's notification producer: what lands on the page's channel
 * from the boards' machines, told as the board's notifications. What is
 * said, and of what, is presentation's (`announcementsOf`); this carries
 * it to the notification center, each on its project's lifetime, in its
 * task's slot — a task that flaps holds one line of news in the center, and
 * one of history, not a column.
 */
import { teamsOf, type Project } from "../../domain/deck";
import { announcementsOf } from "../../presentation/tasks/announcements";
import type { HeldBoard, Landed } from "../../presentation/tasks/boardView";
import { teamNameIn } from "../../presentation/tasks/words";
import { notify } from "../notificationCenter";

export interface TaskProducerDeps {
  projects(): readonly Project[];
}

/** Tell what `landed` announces, on `board` as it stands once it landed. */
export function announceLanded(landed: Landed, board: HeldBoard | null, deps: TaskProducerDeps): void {
  const project = deps.projects().find((candidate) => candidate.id === landed.project);
  // No project, no board to open on a click: say nothing.
  if (!project) return;
  const teamName = (teamId: string | null) => teamNameIn(teamsOf(project), teamId);
  for (const announcement of announcementsOf(landed, board, teamName)) {
    notify({
      ...announcement.words.banner,
      task: announcement.words.line,
      severity: announcement.severity,
      weight: announcement.weight,
      ...(announcement.pause && { pause: announcement.pause }),
      source: { type: "tasks", project: { id: project.id, instance: project.instance }, taskId: announcement.taskId },
      tag: announcement.slot,
    });
  }
}
