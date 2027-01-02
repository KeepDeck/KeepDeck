import type { SessionId } from "../../ipc/generated/lifecycle/SessionId";

/**
 * A pane's terminal, as its views show it: which session's terminal shows
 * through the pane's hole, when the hole's input holds the keyboard, and
 * what the launch overlay says while the program has not spoken yet.
 */

/** A pane's process, as far as the terminal it shows goes: the session it
 * runs in, or ran in. */
export type PaneProcess =
  | { kind: "none" | "starting" | "failed" }
  | { kind: "live"; session: SessionId }
  | { kind: "exited"; session: SessionId | null };

/** The session whose terminal a pane shows: the one its program runs in, or
 * ran in while its terminal is kept — none before the spawn answers, nor
 * when it failed. */
export function shownSession(process: PaneProcess): SessionId | null {
  return process.kind === "live" || process.kind === "exited" ? process.session : null;
}

/** Where a pane's terminal stands for the keyboard. */
export interface PaneKeyboardState {
  /** Its hole has an input to hold the keyboard. */
  input: boolean;
  /** The pane is on screen. */
  visible: boolean;
  /** The pane is the selected one. */
  selected: boolean;
  /** Nothing — a modal, a covering dock — owns the keyboard. */
  keyboardFocusEnabled: boolean;
}

/** Whether a pane's hole holds the keyboard: once it has an input, while the
 * pane is the selected one on screen and nothing covers it. */
export function holdsKeyboard(pane: PaneKeyboardState): boolean {
  return pane.input && pane.visible && pane.selected && pane.keyboardFocusEnabled;
}

/** Where a pane that takes the keyboard puts it: in its hole's input —
 * unless its find bar's field holds it already (`fieldFocused`): a click
 * into the open bar of a pane not selected yet keeps its caret there. */
export function keyboardTakenBy(fieldFocused: boolean): "input" | "field" {
  return fieldFocused ? "field" : "input";
}

/** What a pane says while its agent is on its way up: on the card before the
 * launch, and on the overlay of the launch itself. */
export const STARTING_LABEL = "Starting…";
export const START_FRESH_LABEL = "Start fresh in the team’s current folder";

/** What the launch overlay says: its status's name and its label, and once
 * the wait is judged slow, the notice and the fork's label. */
export interface LaunchingView {
  status: string;
  label: string;
  slow: { notice: string; fork: string } | null;
}

/** The launch overlay's words, `slow` when the wait is judged longer than a
 * healthy start. */
export function launchingView(slow: boolean): LaunchingView {
  return {
    status: "Starting session",
    label: STARTING_LABEL,
    slow: slow ? { notice: "Taking longer than usual", fork: "Fork" } : null,
  };
}
