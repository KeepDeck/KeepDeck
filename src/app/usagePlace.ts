import { findWorkspaceOfPane, paneFrozenTitle, paneWorktree, teamHeldPath, teamOfPane, type Pane, type Team, type TitleAgent, type Workspace } from "../domain/deck";
import type { Place } from "../ipc/generated/usage/Place";

/** The pane, and the workspace it is in; null once it left the deck. */
export function usageSeat(workspaces: readonly Workspace[], paneId: string): { workspace: Workspace; pane: Pane } | null {
  const workspace = findWorkspaceOfPane(workspaces, paneId);
  const pane = workspace?.panes.find((candidate) => candidate.id === paneId);
  return workspace && pane ? { workspace, pane } : null;
}

/** The folder usage is booked under: the project's only one, or the one the
 * team's directory belongs to. A directory outside them stands for itself. */
function homeOf({ folders }: Workspace, team: Team): string {
  const folder = folders.length === 1 ? folders[0] : folders.find(({ id }) => id === team.source?.folderId);
  return folder?.path ?? teamHeldPath(team);
}

/** Where a pane's usage happens: its workspace, its name as it outlives the
 * pane (`paneFrozenTitle`, for which `agents` say what each decorates its
 * titles with), the worktree it works in and the team it is on. */
export function usagePlace(workspace: Workspace, pane: Pane, agents: readonly TitleAgent[]): Place {
  const worktree = paneWorktree(workspace, pane);
  const team = teamOfPane(workspace, pane);
  const home = homeOf(workspace, team);
  return {
    workspaceId: workspace.id,
    workspaceName: workspace.name,
    workspaceCwd: home,
    paneId: pane.id,
    paneName: paneFrozenTitle(pane, agents) ?? "",
    ...(worktree
      ? {
          worktree: {
            path: worktree.cwd,
            repo: home,
            ...(worktree.branch ? { branch: worktree.branch } : {}),
          },
        }
      : {}),
    team: { kind: "member", id: team.id, name: team.name, role: pane.team.role },
  };
}
