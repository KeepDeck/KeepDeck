import { notOnWords } from "./boardWords";

/** The Tasks settings row's one decision: when to say the socket is down
 * — only while the feature is on and the socket is not. Agents reach the
 * board through the socket; the dialog does not. */
export function showTasksSocketHint(tasks: boolean, socketUp: boolean): boolean {
  return tasks && !socketUp;
}

/** Why the setting reads On and the boards are not: the reason the last
 * turn-on was refused with, or null. */
export function notOnHint(tasks: boolean, refusal: string | null): string | null {
  return tasks && refusal !== null ? notOnWords(refusal) : null;
}

/** What the row says while the setting reads Off and the boards are still
 * on — letting go of what they hold, each saving what it owes first: that
 * the Off completes on its own. Null when nothing waits. */
export function offWaitingHint(tasks: boolean, boardsOn: boolean): string | null {
  if (tasks || !boardsOn) return null;
  return "Off is waiting: the boards are still letting go — each saves what it holds first and retries on its own; Off completes once every board has.";
}
