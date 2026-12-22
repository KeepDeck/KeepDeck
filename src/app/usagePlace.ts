import { paneFrozenTitle, paneWorktree, teamOfPane, type Pane, type TitleAgent, type Workspace } from "../domain/deck";
import type { Place } from "../ipc/generated/usage/Place";

/** Where a pane's usage happens: its workspace, its name as it outlives the
 * pane (`paneFrozenTitle`, for which `agents` say what each decorates its
 * titles with), the worktree it works in and the team it is on. */
export function usagePlace(workspace: Workspace, pane: Pane, agents: readonly TitleAgent[]): Place {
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
