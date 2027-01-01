import type { AgentRequest } from "../domain/agents";
import type { LinkedKey, PreviousTeamTarget, TreeSource } from "../domain/lifecycle";
import type { CheckedTeamTarget } from "../ipc/generated/lifecycle/CheckedTeamTarget";
import type { LocationUser } from "../ipc/generated/lifecycle/LocationUser";

/** Where a team starts its sessions, chosen in the agent dialog: a project folder,
 * one of its repository's worktrees, a folder from the system's dialog, or a
 * new worktree. */
export type AgentLocation =
  | { kind: "main"; folderId: string }
  | { kind: "existing"; folderId: string; path: string; registration: LinkedKey }
  /** As the lifecycle checked it: what was shown is what is sent. It may name
   * a folder to add to the project with the team. */
  | { kind: "checked"; checked: CheckedTeamTarget; users: LocationUser[] }
  | {
      kind: "new";
      path: string;
      branch: string;
      /** The local branch the new one forks from. Absent = the repository's
       * HEAD at create time. */
      baseBranch?: string;
      /** What the lifecycle gave with this place: the folder it is made from. */
      source: TreeSource;
      /** The place a standing team leaves, read with this one. */
      previous?: PreviousTeamTarget;
    };

/** What the agent dialog returns — for a new team, or for one new member. */
export interface AgentDialogResult extends AgentRequest {
  /** Where the team starts. Never set for a member. */
  location?: AgentLocation;
}
