import { countByStatus, type Task } from "../../domain/tasks";
import type { StatusCounts } from "../../ipc/generated/tasks/StatusCounts";

/**
 * The card's one line about its board: `4 open · 1 blocked · 2 in review`.
 * "Open" here is what is being or about to be worked (todo, in progress) —
 * narrower than the domain's isOpen, which counts every live rung; parked
 * work (the backlog) is nobody's yet, so the card leaves it out. Blocked and review
 * appear only when they are non-zero, because they are the two states
 * that wait on a person. A board with nothing live but a history says how
 * much is done; a team with no tasks says nothing at all.
 */
export function teamCardTasksLine(tasks: readonly Task[]): string | null {
  return countsLine(countByStatus(tasks));
}

/** The card's line from the counts the board publishes for the team; a
 * team the board holds no task of has none, and says nothing. */
export function countsLine(counts: StatusCounts | undefined): string | null {
  if (counts === undefined) return null;
  const parts: string[] = [];
  const inPlay = counts.todo + counts["in-progress"];
  if (inPlay > 0) parts.push(`${inPlay} open`);
  if (counts.blocked > 0) parts.push(`${counts.blocked} blocked`);
  if (counts.review > 0) parts.push(`${counts.review} in review`);
  if (parts.length === 0 && counts.done > 0) parts.push(`${counts.done} done`);
  return parts.length === 0 ? null : parts.join(" · ");
}
