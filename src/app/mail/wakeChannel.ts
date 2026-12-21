/**
 * Which way a pane is nudged into taking a turn.
 *
 * The nudge itself is one idea — "start a turn, your own channel will carry
 * the words" — and the mail owner states it once. What differs is only how it
 * reaches a process, and that is a fact about the CLI, not about the message:
 * a hook reporter cannot be called, so its pane is typed into; a reporter
 * living inside the agent can be told directly and never needs the terminal.
 *
 * Kept out of the owner deliberately. `mailManager` decides WHETHER a pane is
 * woken, from the clock and the rules; teaching it about agent plugins would
 * put a registry lookup in the middle of the one place in this feature that is
 * pure.
 */
import type { AgentStatus } from "@keepdeck/plugin-api";

export interface WakeChannelDeps {
  /** How this pane's agent is woken. Read PER CALL: a plugin can be enabled
   * or disabled while the deck is up, and a pane can be restarted onto
   * another agent. Absent (or no such pane) reads as the terminal — the
   * floor every CLI meets. */
  channelOf(paneId: string): AgentStatus["wake"] | undefined;
  /** Type the nudge into the pane. False means no live input channel at this
   * instant, which the owner treats as a retry. */
  throughTerminal(paneId: string): boolean;
  /** Ring the doorbell this agent's own reporter is watching. */
  throughBridge(paneId: string): void;
  /** Whether this pane's process announced its agent's companion — what a
   * `"companion"` wake asks before it rings rather than types. */
  hasCompanion(paneId: string): boolean;
}

/**
 * The mail owner's `wake` port, resolved per pane.
 *
 * The bridge branch always answers TRUE, and that is not optimism dressed as
 * a result: there is nothing on this side to observe. A doorbell is a file;
 * whether a reporter is watching, whether the agent is between turns, whether
 * the plugin is even loaded — none of it is visible here, and a guess would
 * only add a second story to the one the mail already tells. A pane that
 * never comes to ask leaves its message waiting and the sender is told so,
 * which is the same ending a terminal nudge into a dead pane reaches.
 *
 * What CAN be observed is a reporter saying its agent turned the turn down,
 * and then the nudge is `lost`: it goes through the terminal, the floor every
 * CLI meets. claude refuses a turn its Mod asks for after the user's Esc,
 * until the user writes — and a line typed into the pane is the user writing,
 * as far as claude can tell. Before the Mod, that line was claude's only
 * wake, and it woke a pane after an Esc like any other.
 */
export function createMailWake(
  deps: WakeChannelDeps,
): (paneId: string, lost: boolean) => boolean {
  return (paneId, lost) => {
    if (typesInto(deps, paneId, lost)) return deps.throughTerminal(paneId);
    deps.throughBridge(paneId);
    return true;
  };
}

/** Whether this pane's wake is typed into its terminal rather than ringing
 * a bell its agent answers: always after a lost ring. */
export function typesInto(
  deps: Pick<WakeChannelDeps, "channelOf" | "hasCompanion">,
  paneId: string,
  lost: boolean,
): boolean {
  if (lost) return true;
  const channel = deps.channelOf(paneId);
  return !(channel === "bridge" || (channel === "companion" && deps.hasCompanion(paneId)));
}
