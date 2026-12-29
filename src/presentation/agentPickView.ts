import {
  AGENT_FEATURE,
  agentHasFeature,
  selectableAgents,
  type AgentInfo,
  type AgentType,
  type SessionStartMode,
} from "../domain/agents";
import { NO_AGENT_MESSAGE } from "../domain/deck";

/** What the dialog's Agent field shows: words in place of a list it cannot
 * offer, the list with the agent picked, or — for the moment between the
 * catalog arriving and a pick being made — nothing at all, rather than an
 * empty status line. */
export type AgentPickView =
  | { kind: "notice"; text: string }
  | { kind: "pick"; value: AgentType; options: AgentOption[] }
  | { kind: "settling" };

/** One line of the Agent list. */
export type AgentOption = Pick<AgentInfo, "id" | "label" | "icon">;

const LOOKING = "Looking for installed agents…";

/** A wait while the catalog is still loading, the way out once it has loaded
 * empty, and the list once there are agents and one is picked. `source` is
 * the agent of a session the dialog opened on: it is listed whatever the
 * catalog says of it, since only the person changes whose session that is. */
export function agentPickView(
  agents: AgentInfo[],
  loading: boolean,
  selected: AgentType | null,
  source: AgentType | null,
): AgentPickView {
  const offered = selectableAgents(agents);
  if (offered.length === 0 && (source === null || selected !== source)) {
    return { kind: "notice", text: loading ? LOOKING : NO_AGENT_MESSAGE };
  }
  if (selected === null) return { kind: "settling" };
  const listed = source === null || offered.some((agent) => agent.id === source);
  const options = listed ? offered : [...offered, agents.find((agent) => agent.id === source) ?? { id: source, label: source }];
  return { kind: "pick", value: selected, options };
}

/** What an agent's plugin declares to be started each way. */
const STARTS_BY: Record<SessionStartMode, string> = {
  new: AGENT_FEATURE.newSession,
  resume: AGENT_FEATURE.resumeSession,
  fork: AGENT_FEATURE.forkSession,
};

/** Whether `agent`'s plugin declares what starting it this way takes. */
export function agentStartsBy(agents: AgentInfo[], agent: AgentType | null, mode: SessionStartMode): boolean {
  return agentHasFeature(agents, agent, STARTS_BY[mode]);
}

/** Why the agent of the session the dialog opened on cannot start this way,
 * said under the Agent field — null when it can. The words send the person
 * back through the dialog: CLIs are looked for as it opens. */
export function sourceAgentBlock(
  agents: AgentInfo[],
  loading: boolean,
  source: AgentType,
  mode: SessionStartMode,
): string | null {
  const agent = agents.find((candidate) => candidate.id === source);
  if (!agent) {
    return loading
      ? LOOKING
      : `“${source}” is not available — install its CLI, enable its plugin in Settings → Plugins and reopen this dialog, or pick another agent`;
  }
  if (!agentStartsBy(agents, source, mode)) {
    return mode === "new" ? `${agent.label} cannot start a new session` : `${agent.label} cannot ${mode} a session`;
  }
  if (!selectableAgents(agents, STARTS_BY[mode]).includes(agent)) {
    return `${agent.label} is not installed — install its CLI and reopen this dialog, or pick another agent`;
  }
  return null;
}
