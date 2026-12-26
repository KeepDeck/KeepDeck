/**
 * Where the person is in the main window's palette (⌘K): the text typed, what
 * they look into without going there, and the way back. A step is a kind of
 * its own, so another thing to look into is another case.
 */

/** What is looked into. */
export type GoToStep = { kind: "team"; id: string };

export interface GoToState {
  text: string;
  /** What is looked into, or null at the first list. */
  step: GoToStep | null;
  /** Where the first list was left for a step, or stands since the way back
   * from one: its text and the row, until something is typed there. */
  left: { text: string; row: string } | null;
}

export const GO_TO_START: GoToState = { text: "", step: null, left: null };

export function typed(state: GoToState, text: string): GoToState {
  return { ...state, text, left: state.step === null ? null : state.left };
}

/** Into `step`, by the row `row`: its list is searched anew. */
export function lookedInto(state: GoToState, step: GoToStep, row: string): GoToState {
  return { text: "", step, left: { text: state.text, row } };
}

/** Back to the first list, as it was left. */
export function steppedBack(state: GoToState): GoToState {
  return { text: state.left?.text ?? "", step: null, left: state.left };
}
