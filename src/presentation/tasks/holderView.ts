/**
 * The agent that has a task in hand: which pane is its holder's, and what
 * that pane says of itself. It is told beside the task's status and never
 * in its place: why a task stands is the board's to say, and an agent that
 * waits may wait over something else.
 */
import type { BoardFacts } from "../../ipc/generated/tasks/BoardFacts";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import type { AgentReach, Pane } from "../../domain/deck";
import { foldFrame, type PaneActivity } from "../../domain/status";
import { AGENT_DOWN_WORDS } from "../agentDownWords";

/** The pane a role works in: its own, or none to be found — nobody on the
 * team has the role, or two panes do. */
export type HolderPane = { kind: "pane"; paneId: string } | { kind: "none" } | { kind: "unclear" };

/** A role, and where it works. */
export interface AgentAt {
  role: string;
  pane: HolderPane;
}

/** What an agent that is up is doing, as its dot tells it. `quiet` is up
 * with nothing running, on its way up, or unable to say. */
export type MemberState = "failed" | "waiting" | "working" | "quiet";

export interface HolderDotView {
  /** The dot: the team's own, by what the agent does. */
  className: string;
  /** Beside the dot, under the name of who it is. */
  state: string;
  /** In a sentence, that of the pane. */
  words: string;
  /** The way to its pane, a press on the state: where it goes, and the same
   * after `words` for who hears it named; null with none to go to. */
  go: { paneId: string; tip: string; name: string } | null;
}

/** The role whose agent a task shows: of work under way that a role has. One
 * with work under way below it shows none: that is where the work is done, and
 * what the pane of whoever coordinates it does says nothing of it. */
export function agentOn({ head, facts }: TaskView, { underWay, person }: Pick<BoardFacts, "underWay" | "person">): string | null {
  return !facts.underWayBelow && underWay.includes(head.status) && head.assignee !== person ? head.assignee : null;
}

/** Where `role` works among a team's `members`. */
export function agentAmong(members: readonly Pick<Pane, "id" | "team">[], role: string): AgentAt {
  const [pane, ...others] = members.filter((member) => member.team.role === role);
  if (pane === undefined) return { role, pane: { kind: "none" } };
  if (others.length > 0) return { role, pane: { kind: "unclear" } };
  return { role, pane: { kind: "pane", paneId: pane.id } };
}

/** What the dot of a member that is up shows. */
export function memberDot(activity: PaneActivity | undefined): MemberState {
  const frame = foldFrame([activity?.state]);
  return frame === "done" || frame === "none" ? "quiet" : frame;
}

const STATE_WORDS: Record<MemberState, { state: string; said: string }> = {
  failed: { state: "failed", said: "failed" },
  waiting: { state: "waits for you", said: "waits for you" },
  working: { state: "working", said: "is working" },
  quiet: { state: "quiet", said: "is quiet" },
};

/** The dot of `holder`, whose pane's agent stands as `reach` says and does
 * `activity`. One that is down says how, whatever it said last: its last
 * wait is no request any more. */
export function holderDotView({ role, pane }: AgentAt, reach: AgentReach | null, activity: PaneActivity | undefined): HolderDotView {
  switch (pane.kind) {
    case "none":
      return { className: "team-dot team-dot--nobody", state: "not on the team", words: `No ${role} on the team`, go: null };
    case "unclear":
      return { className: "team-dot team-dot--nobody", state: "two on the team", words: `Two agents on the team are ${role}`, go: null };
    case "pane": {
      const { paneId } = pane;
      const told = (dot: string, state: string, said: string): HolderDotView => {
        const words = `${role}'s agent ${said}`;
        const tip = `Go to ${role}'s pane`;
        return { className: `team-dot team-dot--${dot}`, state, words, go: { paneId, tip, name: `${words}. ${tip}` } };
      };
      if (reach?.kind === "down") {
        const how = AGENT_DOWN_WORDS[reach.why];
        return told("suspended", how, how);
      }
      const dot = memberDot(activity);
      const { state, said } = STATE_WORDS[dot];
      return told(dot, state, said);
    }
  }
}
