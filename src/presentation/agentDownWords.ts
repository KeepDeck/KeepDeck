import type { AgentDown } from "../domain/deck/agentLifecycle";

/** How an agent that is down stands, said after its name. */
export const AGENT_DOWN_WORDS: Record<AgentDown, string> = {
  suspended: "is suspended",
  stopped: "is stopped",
  "provisioning-failed": "has no directory — its team's could not be created",
  "agent-unavailable": "runs an agent no installed plugin provides",
  "worktree-missing": "has lost its directory",
  "workspace-closed": "has not started — its workspace is not open",
  "workspace-archived": "is in an archived workspace",
  exited: "has exited",
  unconfirmed: "has an unconfirmed process status",
  "failed-to-start": "could not be started",
  stopping: "is stopping",
  suspending: "is being suspended",
  closing: "is being closed",
};

/** Why a message to `to` was not sent: its agent is down, and what would
 * bring it back — each reason its own remedy, because asking the user to
 * "start" an agent no plugin provides sends them after the wrong thing.
 * Nothing is queued — the sender decides. */
export function unreachableText(to: string, why: AgentDown): string {
  if (why === "unconfirmed") return `not sent: ${to} ${AGENT_DOWN_WORDS[why]} — check the session, or write to somebody else`;
  const by = why === "suspended" || why === "suspending" ? " by the user" : "";
  const remedy = ((): string => {
    switch (why) {
      case "suspended":
        return "ask your user to resume it";
      case "stopped":
        return "ask your user to start it";
      case "provisioning-failed":
        return "ask your user to retry it on the team's card";
      case "agent-unavailable":
        return "it cannot start until a plugin provides that agent";
      case "worktree-missing":
        return "ask your user to relocate it";
      case "workspace-closed":
        return "it starts when your user opens that workspace";
      case "workspace-archived":
        return "only your user can restore that workspace";
      case "exited":
        return "ask your user to restart it";
      case "failed-to-start":
        return "ask your user to retry it";
      case "stopping":
        return "ask your user to start it once it has stopped";
      case "suspending":
        return "ask your user to resume it once it has stopped";
      case "closing":
        return "it is going away";
    }
  })();
  return `not sent: ${to} ${AGENT_DOWN_WORDS[why]}${by}, so its agent is not running and would not read it — ${remedy}, or write to somebody else`;
}
