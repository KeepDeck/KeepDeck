/**
 * The one thing KeepDeck types into a pane's terminal: a line saying mail is
 * waiting. Never the mail itself.
 *
 * This channel has a known and UNFIXABLE weakness, and naming it here is the
 * point. Text arriving through a terminal is indistinguishable from text the
 * user typed — there is no envelope, no tag, and no way to tell the model
 * that what follows is another agent's output rather than an instruction from
 * its human. That is survivable for a nudge, which says nothing that matters
 * and only has to make a turn begin. It was NOT survivable for the messages
 * themselves, which is why they no longer travel this way.
 *
 * Two failures ended that. A submit that did not land left a teammate's task
 * sitting in a composer, unsent, and the deck could not tell that from a
 * delivery. And a body pushed at an agent that never asked for it had to be
 * booked as delivered-yet-unread — a state that existed only to describe this
 * channel's ignorance. The words now travel through the labelled channel the
 * turn opens, or through an MCP call the agent makes itself.
 */
import { errorMessage } from "@keepdeck/plugin-api";
import { log } from "../../ipc/log";
import { inputTerminal } from "../../ipc/terminal";
import { livePaneSession } from "../ptyManager";

/**
 * The whole of what the terminal says to an agent that can receive mail
 * properly.
 *
 * It carries no message and names no sender, because it is not a delivery:
 * it exists to make an idle pane take a turn, and a turn beginning is what
 * fires the hook that asks the deck what is waiting. The words then arrive
 * through the agent's own channel, labelled.
 *
 * The last sentence is the fallback and the reason this is not merely a
 * blank line: if the hook does not answer — the plugin is off, the round
 * trip timed out — the agent has still been told where to look. And it says
 * whose line this is, because everything typed into a terminal otherwise
 * reads as the user's.
 */
const WAKE_LINE =
  "[keepdeck] A teammate's message is waiting for you. This line is from KeepDeck, not from your user. If you do not see the message here, read it with the keepdeck mail.inbox tool.";

/**
 * Nudge a pane into taking a turn, without saying anything that matters.
 *
 * False means nothing was written and the caller should try again later: the
 * pane has no live session. A pane that has only just become writable is
 * not yet READING — a line written then sits in the composer and the submit
 * after it is lost, which is how KeepDeck's own words came to sit in an
 * agent's input box unsent. The pane's terminal answers that itself: it
 * holds what the deck writes until its program has had the time to start,
 * then writes it, the line and then its Enter, in order. So a live session
 * is a nudge on its way; a terminal that turns out to have gone with its
 * session is said in the log.
 */
export function wakePaneForMail(paneId: string): boolean {
  const session = livePaneSession(paneId);
  if (session === null) {
    log.debug("web:mail", `${paneId} has no live session yet`);
    return false;
  }
  inputTerminal(session, { kind: "paste", text: WAKE_LINE, submit: true, by: "deck" }).then(
    (took) => {
      if (took !== "taken") log.debug("web:mail", `${paneId}'s session had no terminal for the nudge`);
    },
    (thrown: unknown) => log.warn("web:mail", `${paneId}: the nudge did not go: ${errorMessage(thrown)}`),
  );
  return true;
}
