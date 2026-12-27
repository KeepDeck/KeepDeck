/** Running members by team id, as projected by lifecycle. */
export type RunningTeams = Readonly<Record<string, readonly string[] | undefined>>;

/** One variant per pane, checked against the Rust wire by lifecycleContract. */
export type AgentLifecycle = { [K in LifecycleKind]: { kind: K } }[LifecycleKind];

type LifecycleKind = "running" | "starting" | "restarting" | AgentDown;

/** The variants that have an explanation for a sender. */
export type AgentDown =
  | "stopped"
  | "suspended"
  | "provisioning-failed"
  | "agent-unavailable"
  | "worktree-missing"
  | "workspace-closed"
  | "workspace-archived"
  | "exited"
  | "unconfirmed"
  | "failed-to-start"
  | "closing"
  | "stopping"
  | "suspending";

export function isAgentDown(status: AgentLifecycle | null): status is Extract<AgentLifecycle, { kind: AgentDown }> {
  return status !== null && status.kind !== "running" && status.kind !== "starting" && status.kind !== "restarting";
}

/** The task button and its click use the same decision. A prompt may
 * already own the new terminal before lifecycle confirms the process. */
export function tellInputBlock(
  status: AgentLifecycle | null,
  waiting: boolean,
): AgentDown | "unknown" | "starting" | "restarting" | "waiting" | null {
  if (status === null) return "unknown";
  if (isAgentDown(status) || status.kind === "restarting") return status.kind;
  if (!waiting) return null;
  return status.kind === "starting" ? "starting" : "waiting";
}
