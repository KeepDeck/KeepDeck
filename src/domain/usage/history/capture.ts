import { paneFrozenTitle, paneWorktree, teamOfPane, type Pane, type TitleAgent, type Workspace } from "../../deck";

/** The deck's facts about where usage happened: the pane and its workspace,
 * read back whole with every row the usage history serves. */
export interface UsagePlace {
  workspaceId: string;
  workspaceName: string;
  workspaceCwd: string;
  paneId: string;
  /** Empty while the pane had none of its own. */
  paneName: string;
  worktree?: {
    path: string;
    branch?: string;
    repo: string;
  };
  /** The team the pane was on when its calls were booked, or that it was
   * on none — always recorded; absent only on rows booked before teams were. */
  team?: UsageTeam;
}

/** A team as a usage row remembers it: none, recorded as a fact so that it
 * is never mistaken for a gap to infer; or a member — the team's id, its
 * NAME AT THE TIME (a renamed or disbanded team must still read as what it
 * was called when the money was spent) and the pane's role on it. For an old
 * row the ledger took over from the journal it is the name alone, with what
 * told it (`inferred`). */
export type UsageTeam =
  | { kind: "none" }
  | { kind: "member"; id: string; name: string; role: string; inferred?: "journal" | "branch" };

/** Where a pane's usage happens: its workspace, its name as it outlives the
 * pane (`paneFrozenTitle`, for which `agents` say what each decorates its
 * titles with), the worktree it works in and the team it is on. */
export function usagePlace(workspace: Workspace, pane: Pane, agents: readonly TitleAgent[]): UsagePlace {
  const worktree = paneWorktree(workspace, pane);
  const team = teamOfPane(workspace, pane);
  return {
    workspaceId: workspace.id,
    workspaceName: workspace.name,
    workspaceCwd: workspace.cwd,
    paneId: pane.id,
    paneName: paneFrozenTitle(pane, agents) ?? "",
    ...(worktree
      ? {
          worktree: {
            path: worktree.cwd,
            repo: workspace.cwd,
            ...(worktree.branch ? { branch: worktree.branch } : {}),
          },
        }
      : {}),
    team: { kind: "member", id: team.id, name: team.name, role: pane.team.role },
  };
}
