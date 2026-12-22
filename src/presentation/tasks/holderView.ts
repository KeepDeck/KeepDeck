/**
 * The agent that has a task in hand: which pane is its holder's, and what
 * that pane says of itself. It is told beside the task's status and never
 * in its place: why a task stands is the board's to say, and an agent that
 * waits may wait over something else.
 */
import type { BoardFacts } from "../../ipc/generated/tasks/BoardFacts";
import type { TaskHead } from "../../ipc/generated/tasks/TaskHead";
import { idleReadsAsStopped, type Pane } from "../../domain/deck";
import { foldFrame, type PaneActivity } from "../../domain/status";

/** The pane a role works in: its own, or none to be found — nobody on the
 * team has the role, or two panes do. */
export type HolderPane = { kind: "pane"; paneId: string; stopped: boolean } | { kind: "none" } | { kind: "unclear" };

/** A role, and where it works. */
export interface AgentAt {
  role: string;
  pane: HolderPane;
}

/** What one agent is doing, as its dot tells it. `quiet` is up with nothing
 * running, or unable to say. */
export type MemberState = "failed" | "waiting" | "working" | "quiet" | "suspended";

export interface HolderDotView {
  /** The dot: the team's own, by what the agent does. */
  className: string;
  /** In a word or two, beside the dot. */
  state: string;
  /** In a sentence, that of the pane. */
  words: string;
  /** The way to its pane; null with none to go to. */
  go: { paneId: string; label: string } | null;
}

/** The role whose agent a task shows: of work under way that a role has.
 * An epic shows none: what its coordinator's pane does says nothing of the
 * epic. */
export function agentOn(task: Pick<TaskHead, "kind" | "status" | "assignee">, facts: Pick<BoardFacts, "underWay" | "person">): string | null {
  return task.kind !== "epic" && facts.underWay.includes(task.status) && task.assignee !== facts.person ? task.assignee : null;
}

/** Where `role` works among a team's `members`. A pane on its way up is
 * not stopped: it has nothing to say yet. */
export function agentAmong(members: readonly Pick<Pane, "id" | "team" | "idle">[], role: string): AgentAt {
  const [pane, ...others] = members.filter((member) => member.team.role === role);
  if (pane === undefined) return { role, pane: { kind: "none" } };
  if (others.length > 0) return { role, pane: { kind: "unclear" } };
  return { role, pane: { kind: "pane", paneId: pane.id, stopped: idleReadsAsStopped(pane.idle, false) } };
}

/** What a member's dot shows. A stopped pane is suspended whatever it said
 * last: its last wait is no request any more. */
export function memberDot(stopped: boolean, activity: PaneActivity | undefined): MemberState {
  if (stopped) return "suspended";
  const frame = foldFrame([activity?.state]);
  return frame === "done" || frame === "none" ? "quiet" : frame;
}

const STATE_WORDS: Record<MemberState, { state: string; said: string }> = {
  failed: { state: "failed", said: "failed" },
  waiting: { state: "waits for you", said: "waits for you" },
  working: { state: "working", said: "is working" },
  quiet: { state: "quiet", said: "is quiet" },
  suspended: { state: "suspended", said: "is suspended" },
};

/** The dot of `holder`, whose pane's agent does `activity`. */
export function holderDotView({ role, pane }: AgentAt, activity: PaneActivity | undefined): HolderDotView {
  switch (pane.kind) {
    case "none":
      return { className: "team-dot team-dot--nobody", state: "not on the team", words: `No ${role} on the team`, go: null };
    case "unclear":
      return { className: "team-dot team-dot--nobody", state: "two on the team", words: `Two agents on the team are ${role}`, go: null };
    case "pane": {
      const state = memberDot(pane.stopped, activity);
      const { state: word, said } = STATE_WORDS[state];
      return { className: `team-dot team-dot--${state}`, state: word, words: `${role}'s agent ${said}`, go: { paneId: pane.paneId, label: `Go to ${role}'s pane` } };
    }
  }
}
