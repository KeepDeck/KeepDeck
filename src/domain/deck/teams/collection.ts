/**
 * Questions about a project's teams: which team a pane is on, which team a
 * name means, who is on a team, and what the next team is called.
 *
 * Membership is derived from the panes — a pane holds its team's id — so a
 * project never carries a member list that could disagree with the panes
 * that actually hold the roles. The team OBJECTS live on the project; the
 * roster is a question asked of the panes.
 */
import type { Pane } from "../panes/model";
import type { Project } from "../projects";
import { teamNameKey, type Team } from "./model";

/** The project's teams. Sparse on the project like every other optional
 * field, so a project with none carries no key; read through this. */
export function teamsOf(project: Pick<Project, "teams">): readonly Team[] {
  return project.teams ?? [];
}

// Deck transitions replace the arrays. Keep indexes for exactly that
// version, including when a project is reused across deck revisions.
const teamsById = new WeakMap<readonly Team[], Map<string, Team>>();
const rosters = new WeakMap<readonly Pane[], Map<string, Pane[]>>();

/** The team with `id`, if the project has it. */
export function findTeam(
  project: Pick<Project, "teams">,
  id: string,
): Team | undefined {
  if (!project.teams) return undefined;
  let index = teamsById.get(project.teams);
  if (!index) {
    index = new Map(project.teams.map((team) => [team.id, team]));
    teamsById.set(project.teams, index);
  }
  return index.get(id);
}

/** Whether no team id repeats anywhere in the deck. A team id routes mail
 * across projects ([`findTeamInDeck`] takes the first match), so two
 * teams sharing one is a deck to refuse, not one to read. */
export function teamIdsAreUnique(projects: readonly Pick<Project, "teams">[]): boolean {
  const ids = projects.flatMap((project) => teamsOf(project).map((team) => team.id));
  return new Set(ids).size === ids.length;
}

/** The team with `id` anywhere in the deck, and the project holding it —
 * by id alone: an id is unique deck-wide, a name only inside a project. */
export function findTeamInDeck<W extends Pick<Project, "teams">>(
  projects: readonly W[],
  id: string,
): { project: W; team: Team } | undefined {
  for (const project of projects) {
    const team = findTeam(project, id);
    if (team) return { project, team };
  }
  return undefined;
}

/** The team a person means by `name` — matched by [`teamNameKey`], so "API"
 * finds the team they called "api". */
export function findTeamByName(
  project: Pick<Project, "teams">,
  name: string,
): Team | undefined {
  const key = teamNameKey(name);
  return teamsOf(project).find((team) => teamNameKey(team.name) === key);
}

/** The team `pane` is on — every agent is on one. Total: the deck reader
 * sets aside a file whose pane names a team its project does not hold,
 * and every transition seats a pane on a team that is there, so a miss is
 * a broken deck or a pane asked of a project not its own, and says so. */
export function teamOfPane(project: Pick<Project, "teams">, pane: Pick<Pane, "team">): Team {
  const team = findTeam(project, pane.team.teamId);
  if (!team) throw new Error(`the deck holds no team ${pane.team.teamId} for this pane`);
  return team;
}

/** The name of the team `pane` is on. What every badge and roster prints;
 * the one reading of "the team's name" off a pane. */
export function teamNameOf(project: Pick<Project, "teams">, pane: Pick<Pane, "team">): string {
  return teamOfPane(project, pane).name;
}

/** The panes on team `teamId`, in deck order. */
export function membersOf(
  project: Pick<Project, "panes">,
  teamId: string,
): Pane[] {
  let index = rosters.get(project.panes);
  if (!index) {
    index = new Map();
    for (const pane of project.panes) {
      const id = pane.team.teamId;
      const group = index.get(id);
      if (group) group.push(pane);
      else index.set(id, [pane]);
    }
    rosters.set(project.panes, index);
  }
  // Existing callers own the returned list, never the cached roster.
  return index.get(teamId)?.slice() ?? [];
}

/** Every team id the deck holds, across projects — what a fresh id
 * must not repeat. */
export function teamIdsOf(projects: readonly Pick<Project, "teams">[]): Set<string> {
  return new Set(projects.flatMap((project) => teamsOf(project).map((team) => team.id)));
}
