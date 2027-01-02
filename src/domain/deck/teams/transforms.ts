/**
 * The team transforms: one project list in, the next one out.
 *
 * Pure and total like the pane transforms: an unknown project or pane
 * leaves the list untouched, and a change that changes nothing returns the
 * SAME array so nothing re-renders.
 */
import type { Pane, PaneTeam } from "../panes/model";
import type { Project } from "../projects";
import type { Team } from "./model";

/** Apply a team-list transform to the project with `id`, leaving the rest
 * as-is — the team-side twin of `mapProject`. An emptied list leaves the
 * key off the project, so the sparse shape survives every edit. */
export function mapProjectTeams(
  projects: Project[],
  id: string,
  transform: (teams: readonly Team[]) => readonly Team[],
): Project[] {
  return projects.map((project) => {
    if (project.id !== id) return project;
    const next = transform(project.teams ?? []);
    if (next === project.teams) return project;
    if (next.length === 0) {
      const { teams: _none, ...rest } = project;
      return rest;
    }
    return { ...project, teams: [...next] };
  });
}

/**
 * Write one pane's membership — by team ID, and the ONE primitive every
 * membership write goes through. There is no delete: every agent is on a
 * team.
 *
 * It neither finds nor makes a team. Whether `teamId` names a team the
 * project has and whether the team has room are `joinTeam`'s and
 * `settleRoster`'s questions; whether the role is free is the role
 * catalog's, judged by the deck's owner — all asked before this is
 * reached. A membership spoken by NAME does not exist here any more: a name
 * is an address, and the one thing that ever minted a team from a name
 * minted a roster with no directory — and a directory is what an agent
 * runs in.
 *
 * The SAME array for an unknown project or pane, and for a write of what
 * is already there.
 */
export function setMembership(
  projects: Project[],
  projectId: string,
  paneId: string,
  team: PaneTeam,
  start?: Pane["start"],
): Project[] {
  const project = projects.find((candidate) => candidate.id === projectId);
  const pane = project?.panes.find((candidate) => candidate.id === paneId);
  if (!project || !pane) return projects;
  if (pane.team.teamId === team.teamId && pane.team.role === team.role && pane.team.roleId === team.roleId) {
    return projects;
  }
  return projects.map((candidate) =>
    candidate.id !== projectId
      ? candidate
      : { ...candidate, panes: candidate.panes.map((p) => (p.id === paneId ? { ...p, team, start } : p)) },
  );
}
