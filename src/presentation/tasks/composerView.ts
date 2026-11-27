/**
 * The two places a person types into the board — the comment composer
 * and the new-task form — decided apart from the markup: whether what
 * they typed may be sent, by the domain's own rule, never by a second
 * copy of it.
 */
import { bodyProblem, commentProblem, titleProblem } from "../../domain/tasks";
import type { Measure } from "../../ipc/generated/tasks/Measure";

/** Whether a comment draft may be sent now. */
export function canSendComment(draft: string, sending: boolean): boolean {
  return !sending && commentProblem(draft) === null;
}

/** Whether a new task with this title and brief may be created. */
export function canCreateTask(title: string, body: string): boolean {
  return titleProblem(title) === null && bodyProblem(body) === null;
}

/** Whether a comment may be sent now, as the board measured its draft:
 * not while one is out, nor before the draft is measured, nor with a
 * problem the board would refuse it for. */
export function canSendMeasured(draft: Measure | null, sending: boolean): boolean {
  return !sending && draft !== null && draft.problem === null;
}

/** Whether a new task may be created, as the board measured its title and
 * brief. */
export function canCreateMeasured(title: Measure | null, body: Measure | null): boolean {
  return title !== null && title.problem === null && body !== null && body.problem === null;
}
