import { paneBlock, type Pane } from "./panes";
import type { Project } from "./projects";

/**
 * What a pane's BODY shows — one answer to "is this thing running", for every
 * surface that asks.
 *
 * Whether a process should exist is the lifecycle machine's to decide; this
 * decides what the user sees while it does or doesn't. They are deliberately
 * separate — a pane can legitimately have no process and still show a
 * terminal's scrollback, and a reason the machine keeps a pane waiting on is
 * not always a card. The render once rebuilt the whole conjunction by hand
 * at two more sites, each spelling out
 * `!spec && !idle && !provisioning && !unavailable`.
 *
 * Being a hand-written ladder is what made it silently incomplete. A new hold
 * reason — a quota gate, an unreachable endpoint — had no rung, so every pane
 * in that state fell through to "waiting" and sat on "Starting…" forever
 * with nothing failing to compile. Adding a member here is a compile error at
 * every consumer instead.
 */
export type PaneBody =
  /** Its worktree is still being created; there is nothing to run in yet. */
  | "provisioning"
  /** No installed plugin provides its agent — that explains the pane whatever
   * else is also true of it. */
  | "agent-unavailable"
  /** It carries an idle marker: the card reads the marker for the reason. */
  | "stopped"
  /** Its plan build failed — an error tile with a retry, rather than a
   * placeholder that never resolves. */
  | "plan-failed"
  /** No plan yet. The honest reading of "we don't know what to run". */
  | "waiting"
  /** A plan exists: mount the terminal. */
  | "terminal";

/** What the answer cannot read off the pane itself. */
export interface PaneBodyEnv {
  /** A plugin currently provides this pane's agent — and the catalog has
   * settled enough to say so, since "not loaded yet" is not "missing". */
  agentAvailable: boolean;
  /** Its spawn plan is built and published. */
  hasPlan: boolean;
  /** The machine holds its plan as failed, for the attempt it shows now. */
  planFailed: boolean;
}

export function paneBody(
  project: Pick<Project, "teams">,
  pane: Pane,
  env: PaneBodyEnv,
): PaneBody {
  // The shared head, asked once rather than restated: provisioning makes
  // everything else moot, an absent agent explains the pane whatever else is
  // true, and a marker means someone put it down.
  const block = paneBlock(project, pane, env.agentAvailable);
  // A failed plan the machine holds now is the newest answer: over a marker
  // still saying the pane rises — its plan failed before the marker was
  // cleared — and over a plan left from before it was made again. A pane put
  // down stays down by its marker.
  const rising = block === null || (block.kind === "stopped" && block.by.reason === "waking");
  if (env.planFailed && rising) return "plan-failed";
  if (block) return block.kind === "stopped" ? "stopped" : block.kind;
  return env.hasPlan ? "terminal" : "waiting";
}
