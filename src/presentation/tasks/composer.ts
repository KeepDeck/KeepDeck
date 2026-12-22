/**
 * The comment composer's life: what is typed, what is in flight, and what
 * a finished send may clear — only the text it sent, and only when it was
 * accepted. Typing while a send is out is kept: a person who added to the
 * draft has not sent that yet.
 */
import type { Measure } from "../../ipc/generated/tasks/Measure";
import { canSendMeasured } from "./composerView";

export interface ComposerState {
  draft: string;
  /** The text in flight, or null while nothing is. */
  sending: string | null;
}

export const EMPTY_COMPOSER: ComposerState = { draft: "", sending: null };

export function typeDraft(state: ComposerState, text: string): ComposerState {
  return { ...state, draft: text };
}

/** Whether the draft may be sent now, as the board measured it. */
export function composerSendable(state: ComposerState, draft: Measure | null): boolean {
  return canSendMeasured(draft, state.sending !== null);
}

/** Start sending the draft when it is `sendable` — or nothing. */
export function beginSendAs(state: ComposerState, sendable: boolean): { state: ComposerState; body: string } | null {
  if (!sendable) return null;
  return { state: { ...state, sending: state.draft }, body: state.draft };
}

/** The send came back. Accepted, it clears the draft — unless the draft
 * has moved on since; refused, it keeps everything. */
export function finishSend(state: ComposerState, accepted: boolean): ComposerState {
  const cleared = accepted && state.draft === state.sending;
  return { draft: cleared ? "" : state.draft, sending: null };
}
