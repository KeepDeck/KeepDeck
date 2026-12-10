import type { RunSession } from "./sessions";

/**
 * The Run panel's own presentation: what a run's log box shows, whether the
 * person's input reaches the shown run, and the panel's words. Pure, so the
 * components only map what these say.
 */

/** What a run's log box shows: its terminal, kept by the host — after an
 * exit too — or, when the spawn failed, why; or nothing yet. */
export type RunLogView =
  | { kind: "terminal"; terminal: string }
  | { kind: "failed"; text: string }
  | { kind: "starting" };

export function logOf(session: RunSession): RunLogView {
  if (session.terminal !== null) return { kind: "terminal", terminal: session.terminal };
  if (session.status.kind === "failed") return { kind: "failed", text: spawnFailedText(session.status.message) };
  return { kind: "starting" };
}

/** The spawn failure as the log box says it — the OS error belongs in the
 * session's log, not just a status chip, so the WHY (e.g. a deleted worktree
 * dir named by the error) stays visible. */
export function spawnFailedText(message: string): string {
  return `spawn failed: ${message}`;
}

/** Whether the person's input through the log reaches the shown run: only
 * the one the input toggle armed (`armedId`), and only while it runs — so a
 * switch to another run or the process exiting disarms with no bookkeeping. */
export function takesInput(shown: RunSession | undefined, armedId: string | null): boolean {
  return shown !== undefined && armedId === shown.id && shown.status.kind === "running";
}

/** What the "Open in" button says it will do — its tooltip and accessible
 * name. */
export function openInTitle(target: string, app: string): string {
  return `Open ${target} in ${app}`;
}
