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
  | "suspending";

export function isAgentDown(status: AgentLifecycle | null): status is Extract<AgentLifecycle, { kind: AgentDown }> {
  return status !== null && status.kind !== "running" && status.kind !== "starting" && status.kind !== "restarting";
}
