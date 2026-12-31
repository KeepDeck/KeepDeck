import type { ModelChoice } from "@keepdeck/plugin-api";
import type { AcceptedBinding } from "./sessionBinding";

/** What a conversation runs on, and when its agent said so. */
export interface ReportedModel {
  choice: ModelChoice;
  /** When the report was received, ISO 8601 UTC. */
  observedAt: string;
}

/**
 * What each pane's agent last said its conversations run on, in the pane's
 * present terminal. A report lands under the conversation it names, so an
 * early one waits for its binding and a late one disturbs nobody.
 *
 * No snapshot and no listeners: an agent repeats itself on a timer, and that
 * must redraw nothing. Read it when asked.
 */
export interface PaneModels {
  /** Keep one admitted, live report of a main conversation. */
  report(paneId: string, terminalId: number, sessionId: string, said: ReportedModel): void;
  /** The pane's terminal is in this conversation now. */
  bound(binding: AcceptedBinding): void;
  /** The pane's agent left its conversation for none. */
  unbound(paneId: string): void;
  /** The last word on a conversation from this terminal. */
  last(paneId: string, terminalId: number, sessionId: string): ReportedModel | undefined;
  /** The pane's process is retiring, and all it said goes with it. */
  clear(paneId: string): void;
  /** Drop the panes that no longer exist. */
  retain(live: ReadonlySet<string>): void;
}

interface Terminal {
  id: number;
  /** The conversation this terminal bound. Not the pane's session: a resume
   * fills that in before the process has said anything. */
  bound?: string;
  said: Map<string, ReportedModel>;
  /** The conversations whose last word the journal has not been given. */
  owed: Set<string>;
}

/** `ran` gets a report of the bound conversation once, as it arrives. Of those
 * that came before the binding it gets the last one, at the binding. Binding
 * again repeats nothing, since another pane may have run the conversation on
 * something else meanwhile. */
export function createPaneModels(
  ran: (paneId: string, sessionId: string, choice: ModelChoice, at: string) => void,
): PaneModels {
  const terminals = new Map<string, Terminal>();

  const terminalOf = (paneId: string, id: number): Terminal => {
    const held = terminals.get(paneId);
    if (held?.id === id) return held;
    const fresh: Terminal = { id, said: new Map(), owed: new Set() };
    terminals.set(paneId, fresh);
    return fresh;
  };

  const settle = (paneId: string, { bound, said, owed }: Terminal) => {
    const word = bound !== undefined && owed.delete(bound) ? said.get(bound) : undefined;
    if (bound !== undefined && word) ran(paneId, bound, word.choice, word.observedAt);
  };

  return {
    report(paneId, terminalId, sessionId, word) {
      const terminal = terminalOf(paneId, terminalId);
      terminal.said.set(sessionId, word);
      terminal.owed.add(sessionId);
      settle(paneId, terminal);
    },
    bound({ paneId, terminalId, sessionId }) {
      if (terminalId === undefined) return;
      const terminal = terminalOf(paneId, terminalId);
      terminal.bound = sessionId;
      settle(paneId, terminal);
    },
    unbound(paneId) {
      const terminal = terminals.get(paneId);
      if (terminal) terminal.bound = undefined;
    },
    last(paneId, terminalId, sessionId) {
      const terminal = terminals.get(paneId);
      return terminal?.id === terminalId ? terminal.said.get(sessionId) : undefined;
    },
    clear(paneId) {
      terminals.delete(paneId);
    },
    retain(live) {
      for (const paneId of [...terminals.keys()]) if (!live.has(paneId)) terminals.delete(paneId);
    },
  };
}
