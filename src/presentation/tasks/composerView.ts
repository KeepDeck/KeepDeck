/**
 * The comment composer, decided apart from the markup: whether what the
 * person typed may be sent, as the board measured it, never by a second
 * copy of its rule. The new-task form's is `formNow`.
 */
import type { Measure } from "../../ipc/generated/tasks/Measure";

/** Whether a comment may be sent now, as the board measured its draft:
 * not while one is out, nor before the draft is measured, nor with a
 * problem the board would refuse it for. */
export function canSendMeasured(draft: Measure | null, sending: boolean): boolean {
  return !sending && draft !== null && draft.problem === null;
}
