/** What the commands that start and control agents say of themselves, to the
 * agent that reads them, and what they refuse before the catalog is asked. */
export const CONTROL_WORDS = {
  /** Ends the description of every command that controls agents. */
  needs: "An agent needs the manageAgents power and can do this on its own team only. It acts at once, and your user is not asked",
  /** Ends the description of the commands that start one. */
  needsToStart: "An agent needs the manageAgents power. Your user is not asked",
  deleteWorktree:
    "Also clean up the team's worktree. False when omitted: the folder stays. True discards uncommitted changes in it and deletes the branches made there, commits that were never pushed included, so save the work first. The workspace's own folder, a folder another team works in and one that is no linked git worktree always stay. When a person asks, their dialog decides instead",
  notAPane: "only an agent pane can manage agents this way — this connection is not attached to one",
  moved: "what you named has changed since you asked. Check workspace.list and try again",
} as const;
