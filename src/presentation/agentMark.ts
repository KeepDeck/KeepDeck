/**
 * The mark an agent wears wherever one is drawn small — and, folded over its
 * members, a team's: what it is doing, and with nothing to say of that,
 * whether it runs at all.
 *
 *   failed › waiting › working › done › idle › starting › stopped
 *
 * The first four are the pane ladder's (`foldFrame`). The last three tell
 * apart what it calls `none`: up and free, on its way up by itself, and not
 * running until somebody acts. One agent up is enough for a team to be up,
 * so a team reads as stopped only when none of its agents runs.
 */
import { isAgentDown, type AgentLifecycle } from "../domain/deck";
import { foldFrame, type PaneActivity } from "../domain/status";

export type AgentMark = "failed" | "waiting" | "working" | "done" | "idle" | "starting" | "stopped";

/** The mark of a pane's agent, by its id. */
export type MarkOf = (paneId: string) => AgentMark;

/** The mark of an agent that stands as `reach` says and does `activity`. One
 * that is down is stopped whatever it said last. A pane the machine does not
 * show yet is starting, as the machine says of one it knows too little of:
 * up and free is said only of an agent known to run. */
export function agentMark(reach: AgentLifecycle | null, activity: Pick<PaneActivity, "state"> | undefined): AgentMark {
  if (isAgentDown(reach)) return "stopped";
  if (reach?.kind !== "running") return "starting";
  const frame = foldFrame([activity?.state]);
  return frame === "none" ? "idle" : frame;
}

/** The mark of several together: the loudest thing any of them does, else
 * the most awake of them. Nobody at all is nobody running. */
export function foldMarks(marks: readonly AgentMark[]): AgentMark {
  const frame = foldFrame(marks.map((mark) => (mark === "idle" || mark === "starting" || mark === "stopped" ? undefined : mark)));
  if (frame !== "none") return frame;
  if (marks.includes("idle")) return "idle";
  return marks.includes("starting") ? "starting" : "stopped";
}
