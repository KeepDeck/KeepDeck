import type { AgentDown } from "../domain/deck/agentReach";

/** How an agent that is down stands, said after its name. */
export const AGENT_DOWN_WORDS: Record<AgentDown, string> = {
  suspended: "is suspended",
  parked: "was restored without starting",
  "provisioning-failed": "has no directory — its team's could not be created",
  "agent-unavailable": "runs an agent no installed plugin provides",
  "worktree-missing": "has lost its directory",
  "workspace-closed": "has not started — its workspace is not open",
  "workspace-archived": "is in an archived workspace",
  exited: "has exited",
  "failed-to-start": "could not be started",
  suspending: "is being suspended",
  leaving: "is being closed",
};
