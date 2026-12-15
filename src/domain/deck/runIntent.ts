import type { ResumeOrigin } from "../agents";
import {
  paneBlock,
  paneCanPark,
  paneResumeSessionId,
  type Pane,
  type PaneStopped,
} from "./panes";
import type { AgentType } from "../agents";
import type { PanePhase } from "../lifecycle";
import type { Workspace } from "./workspaces";

/**
 * Whether a pane MAY have a process behind it right now, and when it may not,
 * why. One question, one answer — it was previously re-derived at every site
 * that needed it (the revive sweep's four-condition gate, the render's
 * card ladder, the suspend guard), each with its own order, which is how the
 * same pane came to read as running to one surface and stopped to another.
 *
 * This is the PROCESS question only. How a pane PRESENTS itself — dimmed,
 * marked in the tray, which card it shows — is a separate question with a
 * deliberately different shape: a suspended pane whose plugin was disabled is
 * both stopped by its user and unavailable, and the two facts are shown
 * together. Presentation reads `pane.idle` directly; do not derive it from
 * here.
 *
 * Pure: everything that is observed rather than recorded arrives in
 * [`PaneRunEnv`], so the decision is testable without a probe, a plugin host
 * or a render.
 */
export type PaneRunIntent =
  /** A process should be behind this pane. `resume` names the conversation it
   * must come back to, or null to start a new one. */
  | { kind: "run"; resume: PaneResume | null }
  /** No process, and why not. */
  | { kind: "hold"; reason: PaneHoldReason };

/** The recorded session a pane comes back to, and who asked — the origin is
 * what decides whether a rejected id may quietly become a new conversation. */
export interface PaneResume {
  sessionId: string;
  origin: ResumeOrigin;
}

export type PaneHoldReason =
  /** Its worktree is still being created (or failed): there is no directory to
   * run in yet, and spawning would land in somebody else's. `failed` says
   * the create is waiting for Retry rather than still running. */
  | { kind: "provisioning"; failed: boolean }
  /** No installed plugin provides this pane's agent. Spawning would run the
   * bare agent id as a command, and the session-presence check would answer
   * "absent" for a store it cannot read and wipe a binding that resumes fine
   * once the plugin is back. */
  | { kind: "agent-unavailable"; agent: AgentType }
  /** It is down by a decision — the user's (`suspended`, dated) or the launch
   * policy's (`parked`). The marker is carried whole rather than flattened to
   * a flag: a wake that fails has to put the pane back exactly where it was. */
  | { kind: "stopped"; by: PaneStopped }
  /** Its directory is gone. It needs relocating, not retrying. */
  | { kind: "worktree-missing"; dir: string }
  /** Its workspace is not on screen. Deliberate economy, not laziness for its
   * own sake: a workspace nobody has opened may never be used, and starting
   * its agents costs memory, CPU and API budget for nothing. It applies to
   * EVERY pane that has no process yet, not only to restored ones — a pane
   * minted moments before the user switched away is as unopened as any other,
   * and gating on the restore marker left that hole.
   *
   * A pane asked for BY NAME (a clicked Resume, `agent.resume` with a
   * workspace argument) is exempt: that request must reach a pane off screen,
   * or it strands it in a state that is neither running nor durably stopped.
   *
   * NOT a reason to end anything. A pane already running when its workspace
   * leaves the screen holds here and keeps running — reading this as "must not
   * have a process" would kill every background agent on a switch. */
  | { kind: "workspace-inactive" }
  /** Its workspace is archived. Nothing starts there — no debt, no click, no
   * launch policy is an exception — until the person restores it. Stopping
   * what still runs is the archive's own job; this only keeps anything new
   * from starting. */
  | { kind: "workspace-archived" }
  /** The lifecycle machine has it in hand — taking it down, suspending or
   * restarting it, or holding it suspended. Nothing starts until the machine
   * says it is live again. */
  | { kind: "lifecycle"; phase: Exclude<PanePhase, "live"> };

/** What the decision cannot read off the pane itself. */
export interface PaneRunEnv {
  /** This pane's workspace is archived — asked before everything else. */
  workspaceArchived: boolean;
  /** A plugin currently provides this pane's agent. */
  agentAvailable: boolean;
  /** The probe's verdict that the pane's directory is gone, else null. */
  missingDir: string | null;
  /** This pane's workspace is the one on screen. */
  workspaceActive: boolean;
  /** The launch policy: restored agents come back stopped rather than
   * resuming. Read LIVE and asked HERE, not applied once to the deck at
   * hydration — a pane that has not started yet is exactly what the setting
   * governs, whether it was restored a second ago or has been waiting in an
   * unopened workspace since the app booted. */
  parkOnLaunch: boolean;
  /**
   * A start is OWED to this pane and has not happened yet.
   *
   * Three kinds of debt, one rule. Something was asked for it by name — a
   * clicked Resume, `agent.resume` with a workspace argument, a Start fresh;
   * its process was deliberately retired on the promise of another — a
   * restart, or the one-shot recovery for a boot resume the CLI rejected;
   * or it is a newcomer an add door asked for — a member an agent's
   * `team.add` or the person's "+ Member" seated.
   *
   * The unopened-workspace economy governs panes that would rise on their
   * OWN. None of these would: each is a process the app has already taken
   * away, or one a user — or the agent that asked for it — is waiting for.
   * Holding them would leave a pane neither running nor durably stopped.
   *
   * Separate from the pane's own `waking` origin because that marker is
   * cleared the moment a wake succeeds, one pass BEFORE the process is
   * acquired — and a restart never sets it at all.
   */
  startOwed: boolean;
  /** The lifecycle machine's phase of this pane; null before its snapshot
   * names it. Anything but `live` holds the pane, whoever asks. */
  phase: PanePhase | null;
}

export function paneRunIntent(
  ws: Pick<Workspace, "teams">,
  pane: Pane,
  env: PaneRunEnv,
): PaneRunIntent {
  // First, ahead of every exemption below: an archived workspace runs
  // nothing, whoever asks and whatever is owed.
  if (env.workspaceArchived) return hold({ kind: "workspace-archived" });
  // The machine's own hold, the same way: whatever it is doing to the pane,
  // nothing new starts behind it.
  if (env.phase !== null && env.phase !== "live") return hold({ kind: "lifecycle", phase: env.phase });
  // The shared head — see [`paneBlock`]. Ordered by what makes the others
  // moot, and asked in one place because the card ladder needs the same three
  // answers in the same order.
  const block = paneBlock(ws, pane, env.agentAvailable);
  // A `stopped` block is NOT a refusal on its own: a pane on its way up
  // carries a marker too, and the rest of this decision is about that case.
  if (block && block.kind !== "stopped") return hold(block);
  const idle = pane.idle;
  // No marker: nothing about this pane says it should stay down. It may still
  // have to wait for its workspace — whether a process ALREADY exists is the
  // caller's half of the comparison, and an existing one is never disturbed by
  // a hold.
  if (!idle) {
    return env.workspaceActive || env.startOwed
      ? { kind: "run", resume: null }
      : hold({ kind: "workspace-inactive" });
  }
  if (idle.reason !== "waking") return hold({ kind: "stopped", by: idle });
  // The launch policy, before anything that describes HOW the pane would come
  // up: a pane it holds is not starting, so whether its directory still exists
  // and which workspace is on screen are questions about a start that is not
  // happening. A pane asked for BY NAME is exempt — the policy governs what
  // rises on its own, not what a user just asked for.
  if (env.parkOnLaunch && paneCanPark(pane)) {
    return hold({ kind: "stopped", by: { reason: "parked" } });
  }
  if (env.missingDir !== null) {
    return hold({ kind: "worktree-missing", dir: env.missingDir });
  }
  if (!env.workspaceActive && idle.origin !== "manual" && !env.startOwed) {
    return hold({ kind: "workspace-inactive" });
  }
  // A remote pane answers null here (its conversation lives on the server, so
  // a local resume would be a different one) — the one predicate, not a second
  // copy of the rule.
  const sessionId = paneResumeSessionId(pane);
  return {
    kind: "run",
    resume: sessionId ? { sessionId, origin: idle.origin } : null,
  };
}

function hold(reason: PaneHoldReason): PaneRunIntent {
  return { kind: "hold", reason };
}

/** What the pane's process is doing, as the pty layer knows it — the half of
 * "is its agent there" that the deck's record cannot answer. */
export type PaneProcess = "none" | "starting" | "live" | "exited" | "failed";

/**
 * Whether the pane's agent would read something sent to it now — the run
 * decision above, met with what the process is actually doing (task-557).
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
  /** Down by a decision: the user's (alone or with its team), or the launch
   * policy's. */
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
  /** Its spawn, or the plan for it, failed. */
  | "failed-to-start"
  /** The lifecycle is taking it down. */
  | "leaving"
  /** The lifecycle is suspending it. */
  | "suspending";

export function agentReach(
  intent: PaneRunIntent,
  process: PaneProcess,
  /** Its last plan build failed, and waits for a retry. */
  planFailed: boolean,
): AgentReach {
  if (intent.kind === "hold") {
    const reason = intent.reason;
    switch (reason.kind) {
      case "lifecycle":
        // A restart brings it back by itself; the rest wait on somebody.
        if (reason.phase === "restarting") return STARTING;
        return down(reason.phase === "suspended" ? "suspended" : reason.phase);
      case "provisioning":
        return reason.failed ? down("provisioning-failed") : STARTING;
      case "agent-unavailable":
      case "worktree-missing":
        return down(reason.kind);
      case "stopped":
        return down(reason.by.reason);
      case "workspace-archived":
        // Down the moment the marker lands — even while the archive is still
        // stopping a live process: mail sent now would never be read.
        return down("workspace-archived");
      case "workspace-inactive":
        // No reason to END anything: a pane already running off screen keeps
        // running. Only one without a process waits on that workspace.
        if (process === "none") return down("workspace-closed");
        break;
    }
  }
  switch (process) {
    case "live":
      return RUNNING;
    case "starting":
      return STARTING;
    case "exited":
      return down("exited");
    case "failed":
      return down("failed-to-start");
    case "none":
      return planFailed ? down("failed-to-start") : STARTING;
  }
}

const RUNNING: AgentReach = { kind: "running" };
const STARTING: AgentReach = { kind: "starting" };
const down = (why: AgentDown): AgentReach => ({ kind: "down", why });
