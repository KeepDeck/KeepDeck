import type { PaneStopped } from "./panes";

/** Running members by team id, as projected by lifecycle. */
export type RunningTeams = Readonly<Record<string, readonly string[] | undefined>>;

/**
 * Whether an agent would read something sent to it now — the lifecycle
 * machine's start view of its pane, met with what its process is actually
 * doing. The machine decides it (`StartView.reach`); this is its wire type
 * seen from the domain, held equal to the generated one by the app's
 * contract test.
 *
 * Asked by every surface that hands an agent something to act on: a message
 * used to be answered "queued — it will land on its own" for a pane its user
 * had suspended with its team, and nothing landed until a person noticed.
 * Three answers, because the sender does three different things next: a
 * running agent reads; one on its way up will, with nobody acting; one that
 * is down will not until somebody does.
 */
export type AgentReach =
  | { kind: "running" }
  /** On its way up by itself: a directory being created, a process
   * spawning, a plan being built. */
  | { kind: "starting" }
  | { kind: "down"; why: AgentDown };

/** Why an agent is down — each a different thing for somebody to do. */
export type AgentDown =
  /** Paused in this run or stopped until explicitly started. */
  | PaneStopped["reason"]
  /** Its team's directory could not be created; the create waits for Retry. */
  | "provisioning-failed"
  /** No installed plugin provides its agent. */
  | "agent-unavailable"
  /** Its directory is gone. */
  | "worktree-missing"
  /** Its workspace is not open, and it has no process: nothing starts it
   * until somebody opens that workspace. */
  | "workspace-closed"
  /** Its workspace is archived: nothing there runs until it is restored. */
  | "workspace-archived"
  /** Its process ended. */
  | "exited"
  /** The session watcher is gone. */
  | "unconfirmed"
  /** Its spawn, or the plan for it, failed. */
  | "failed-to-start"
  /** The lifecycle is taking it down. */
  | "leaving"
  /** The lifecycle is suspending it. */
  | "suspending";
