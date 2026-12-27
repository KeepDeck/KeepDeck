/**
 * The card's way to speak of its task to whoever runs the board: the task's
 * number typed into their agent's input line, for the person to write the
 * rest and send it. The board tells nobody by itself.
 */
import { tellInputBlock, type AgentLifecycle } from "../../domain/deck";
import type { PaneActivity } from "../../domain/status";
import { AGENT_DOWN_WORDS } from "../agentDownWords";

export interface TellView {
  label: string;
  /** What a press does, or why it does nothing. */
  tip: string;
  refused: boolean;
}

/** What is typed for task `taskId`: a space after it, to write on from. */
export const tellText = (taskId: string) => `${taskId} `;

/**
 * The button that tells `runner`, the address of whoever runs the board, or
 * null with nobody. One working or on its way up is told: its terminal keeps
 * what is typed. One that waits for an answer is not: a menu on its screen
 * could take a digit of the number for the choice. `held` while the app asks
 * something over Tasks, which then cannot close.
 */
export function tellView(runner: string | null, reach: AgentLifecycle | null, activity: PaneActivity | undefined, held: boolean): TellView {
  const label = `Tell ${runner ?? "the lead"}`;
  const refusal = tellRefusal(runner, reach, activity, held);
  return { label, tip: refusal ?? `Put this task's number in ${runner}'s input line`, refused: refusal !== null };
}

function tellRefusal(runner: string | null, reach: AgentLifecycle | null, activity: PaneActivity | undefined, held: boolean): string | null {
  if (runner === null) return "Nobody on the team runs its board";
  if (held) return "Answer what the app asks first";
  const block = tellInputBlock(reach, activity?.state === "waiting");
  switch (block) {
    case null: return null;
    case "unknown": return `${runner}'s agent is not running`;
    case "starting": return `${runner} is starting`;
    case "restarting": return `${runner} is restarting`;
    case "waiting": return `${runner} waits for your answer — give it in its pane first`;
    default: return `${runner} ${AGENT_DOWN_WORDS[block]}`;
  }
}
