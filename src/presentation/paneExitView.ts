/**
 * The strip a pane shows under its terminal once the program behind it has
 * ended: what ended it and the ways back — or, when its conversation turned
 * out to be held by a live agent outside the pane, the choice that leaves the
 * person. Everything the strip says and offers is decided here;
 * `PaneExitStrip` only maps it.
 */
import type { AgentRestartMode } from "../domain/agents";

/** How the pane's program ended, as the session registry says. */
export type PaneEnd = { kind: "exited"; code: number | null } | { kind: "failed"; message: string };

/** The outside agent holding the pane's conversation, when its resume was
 * refused for one: `unknown` when the registry could not be reached. */
export interface PaneOccupied {
  registry: "live" | "unknown";
  name: string | null;
}

/** Where the pane's restart stands (`useRestart`). */
export interface PaneExitRestart {
  /** In flight: both choices stay inert until it settles. */
  restarting: boolean;
  /** The last attempt failed or went unanswered. */
  failed: boolean;
  /** Why the machine refused the last attempt, in its words. */
  refusal: string | null;
}

/** What one of the strip's buttons asks for. */
export type PaneExitAct = { kind: "restart"; mode: AgentRestartMode } | { kind: "fork" } | { kind: "leave" };

export interface PaneExitAction {
  act: PaneExitAct;
  label: string;
  tone: "primary" | "secondary";
  disabled: boolean;
}

/** The strip, settled. */
export interface PaneExitView {
  title: string;
  /** The exit code, `terminated`, or why the program did not start. */
  detail: string;
  actions: PaneExitAction[];
  /** Said after the actions: a restart that failed, or the machine's refusal. */
  alerts: string[];
}

export interface PaneExitInput {
  /** How the program ended; none while it runs or never ran. */
  ended: PaneEnd | null;
  occupied: PaneOccupied | null;
  /** The pane is stopped on purpose — parked or suspended. */
  idle: boolean;
  /** Nothing can run the pane's agent. */
  unavailable: boolean;
  /** There is a session to come back to: Restart resumes it, and a fresh
   * start is offered beside it. */
  canResume: boolean;
  /** The restart as it stands; none where the pane offers no restart. */
  restart: PaneExitRestart | null;
  /** The occupied choice can be let go. */
  canLeave: boolean;
}

/**
 * The strip a pane shows, or none. The program must have ended; a
 * conversation held outside the pane is said first, whatever the body shows.
 * Otherwise a stopped or unavailable pane's card already says why nothing
 * runs, and the strip does not say it twice.
 */
export function paneExitView(input: PaneExitInput): PaneExitView | null {
  const { ended, occupied } = input;
  if (!ended) return null;
  if (occupied) return occupiedView(occupied, input.canLeave);
  if (input.idle || input.unavailable) return null;
  return endedView(ended, input.canResume, input.restart);
}

function occupiedView(occupied: PaneOccupied, canLeave: boolean): PaneExitView {
  const live = occupied.registry === "live";
  const fork: PaneExitAction = { act: { kind: "fork" }, label: "Fork a copy", tone: "primary", disabled: false };
  const leave: PaneExitAction = { act: { kind: "leave" }, label: "Leave it", tone: "secondary", disabled: false };
  return {
    title: live ? "This conversation runs in the background" : "This conversation may still run in the background",
    detail: live
      ? occupied.name
        ? `“${occupied.name}” is held by a live agent outside this pane.`
        : "It is held by a live agent outside this pane."
      : "Its agent could not be reached to say either way — nothing was erased.",
    actions: canLeave ? [fork, leave] : [fork],
    alerts: [],
  };
}

function endedView(ended: PaneEnd, canResume: boolean, restart: PaneExitRestart | null): PaneExitView {
  return {
    title: ended.kind === "failed" ? "Agent didn't start" : "Agent exited",
    detail: ended.kind === "failed" ? ended.message : ended.code !== null ? `exit code ${ended.code}` : "terminated",
    actions: restart ? restartActions(canResume, restart.restarting) : [],
    alerts: restart ? [...(restart.failed ? ["Restart failed"] : []), ...(restart.refusal !== null ? [restart.refusal] : [])] : [],
  };
}

/** Restart resumes the session when there is one, else starts fresh; with a
 * session, starting fresh is the second choice. */
function restartActions(canResume: boolean, restarting: boolean): PaneExitAction[] {
  const primary: PaneExitAction = {
    act: { kind: "restart", mode: canResume ? "resume" : "fresh" },
    label: restarting ? "Restarting…" : "Restart agent",
    tone: "primary",
    disabled: restarting,
  };
  if (!canResume) return [primary];
  return [
    primary,
    { act: { kind: "restart", mode: "fresh" }, label: "Start new session", tone: "secondary", disabled: restarting },
  ];
}
