import { findProjectOfPane, paneFrozenTitle, paneWorktree, teamHeldPath, teamOfPane, type Pane, type Team, type TitleAgent, type Project } from "../domain/deck";
import type { Place } from "../ipc/generated/usage/Place";

/** The pane, and the project it is in; null once it left the deck. */
export function usageSeat(projects: readonly Project[], paneId: string): { project: Project; pane: Pane } | null {
  const project = findProjectOfPane(projects, paneId);
  const pane = project?.panes.find((candidate) => candidate.id === paneId);
  return project && pane ? { project, pane } : null;
}

/** The folder usage is booked under: the project's only one, or the one the
 * team's directory belongs to. A directory outside them stands for itself. */
function homeOf({ folders }: Project, team: Team): string {
  const folder = folders.length === 1 ? folders[0] : folders.find(({ id }) => id === team.source?.folderId);
  return folder?.path ?? teamHeldPath(team);
}

/** Where a pane's usage happens: its project, its name as it outlives the
 * pane (`paneFrozenTitle`, for which `agents` say what each decorates its
 * titles with), the worktree it works in and the team it is on. */
export function usagePlace(project: Project, pane: Pane, agents: readonly TitleAgent[]): Place {
  const worktree = paneWorktree(project, pane);
  const team = teamOfPane(project, pane);
  const home = homeOf(project, team);
  return {
    projectId: project.id,
    projectName: project.name,
    projectCwd: home,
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
