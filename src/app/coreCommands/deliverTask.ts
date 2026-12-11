import { inputTerminal } from "../../ipc/terminal";
import { livePaneSession } from "../ptyManager";

/**
 * Delivering a spawn's initial task into its pane.
 *
 * Its own module because it is not a registration: `coreCommands/index.ts`
 * registers the core command set, and an exported operation with its own timing
 * constants sitting inside it is the reason that file's job could not be stated
 * in one sentence.
 */

/** How long task delivery waits for the pane's session to come up — a
 * worktree create plus a CLI start can take a while. Whether its program
 * reads yet is not decided here: the pane's terminal holds what the deck
 * writes until its program has had the time to start, and writes it then,
 * in order. */
const TASK_POLL_MS = 200;
const TASK_POLL_TRIES = 300;

/** Deliver a spawn's initial task into the pane once its session is live:
 * pasted, then sent, as the deck's. Fire-and-forget from the spawn handler:
 * the spawn's outcome is the pane, not the task. Returns whether the pane's
 * terminal took it. */
export async function deliverTask(
  paneIdToWrite: string,
  text: string,
  wait: (ms: number) => Promise<void> = (ms) =>
    new Promise((resolve) => setTimeout(resolve, ms)),
): Promise<boolean> {
  for (let i = 0; i < TASK_POLL_TRIES && livePaneSession(paneIdToWrite) === null; i++) {
    await wait(TASK_POLL_MS);
  }
  const session = livePaneSession(paneIdToWrite);
  if (session === null) return false;
  // One gesture, framed and ordered by the terminal: the text as a paste,
  // then Enter as its own write — a CR inside the paste would be content.
  return (await inputTerminal(session, { kind: "paste", text, submit: true, by: "deck" })) === "taken";
}
