import type { RunSession } from "./sessions";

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

/** The command row and log header share the same port or outcome. */
export function sessionNote(session?: RunSession): string {
  if (!session) return "";
  switch (session.status.kind) {
    case "running":
      return session.port !== undefined ? `:${session.port}` : "";
    case "stopping":
      return "stopping…";
    case "exited":
      return session.status.code === null ? "terminated" : `exit ${session.status.code}`;
    case "failed":
      return "spawn failed";
  }
}

export function metaBad(session?: RunSession): boolean {
  return session?.status.kind === "failed" ||
    (session?.status.kind === "exited" && session.status.code !== 0 && session.status.code !== null);
}

/** What the "Open in" button says it will do — its tooltip and accessible
 * name. */
export function openInTitle(target: string, app: string): string {
  return `Open ${target} in ${app}`;
}
