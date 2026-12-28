/**
 * Questions about a workspace's teams: which team a pane is on, which team a
 * name means, who is on a team, and what the next team is called.
 *
 * Membership is derived from the panes — a pane holds its team's id — so a
 * workspace never carries a member list that could disagree with the panes
 * that actually hold the roles. The team OBJECTS live on the workspace; the
 * roster is a question asked of the panes.
 */
import type { Pane } from "../panes/model";
import type { Workspace } from "../workspaces";
import { teamNameKey, type Team } from "./model";

/** The workspace's teams. Sparse on the workspace like every other optional
 * field, so a workspace with none carries no key; read through this. */
export function teamsOf(ws: Pick<Workspace, "teams">): readonly Team[] {
  return ws.teams ?? [];
}

// Deck transitions replace the arrays. Keep indexes for exactly that
// version, including when a workspace is reused across deck revisions.
const teamsById = new WeakMap<readonly Team[], Map<string, Team>>();
const rosters = new WeakMap<readonly Pane[], Map<string, Pane[]>>();

/** The team with `id`, if the workspace has it. */
export function findTeam(
  ws: Pick<Workspace, "teams">,
  id: string,
): Team | undefined {
  if (!ws.teams) return undefined;
  let index = teamsById.get(ws.teams);
  if (!index) {
    index = new Map(ws.teams.map((team) => [team.id, team]));
    teamsById.set(ws.teams, index);
  }
  return index.get(id);
}

/** Whether no team id repeats anywhere in the deck. A team id routes mail
 * across workspaces ([`findTeamInDeck`] takes the first match), so two
 * teams sharing one is a deck to refuse, not one to read. */
export function teamIdsAreUnique(workspaces: readonly Pick<Workspace, "teams">[]): boolean {
  const ids = workspaces.flatMap((ws) => teamsOf(ws).map((team) => team.id));
  return new Set(ids).size === ids.length;
}

/** The team with `id` anywhere in the deck, and the workspace holding it —
 * by id alone: an id is unique deck-wide, a name only inside a workspace. */
export function findTeamInDeck<W extends Pick<Workspace, "teams">>(
  workspaces: readonly W[],
  id: string,
): { workspace: W; team: Team } | undefined {
  for (const workspace of workspaces) {
    const team = findTeam(workspace, id);
    if (team) return { workspace, team };
  }
  return undefined;
}

/** The team a person means by `name` — matched by [`teamNameKey`], so "API"
 * finds the team they called "api". */
export function findTeamByName(
  ws: Pick<Workspace, "teams">,
  name: string,
): Team | undefined {
  const key = teamNameKey(name);
  return teamsOf(ws).find((team) => teamNameKey(team.name) === key);
}

/** The team `pane` is on — every agent is on one. Total: the deck reader
 * sets aside a file whose pane names a team its workspace does not hold,
 * and every transition seats a pane on a team that is there, so a miss is
 * a broken deck or a pane asked of a workspace not its own, and says so. */
export function teamOfPane(ws: Pick<Workspace, "teams">, pane: Pick<Pane, "team">): Team {
  const team = findTeam(ws, pane.team.teamId);
  if (!team) throw new Error(`the deck holds no team ${pane.team.teamId} for this pane`);
  return team;
}

/** The name of the team `pane` is on. What every badge and roster prints;
 * the one reading of "the team's name" off a pane. */
export function teamNameOf(ws: Pick<Workspace, "teams">, pane: Pick<Pane, "team">): string {
  return teamOfPane(ws, pane).name;
}

/** The panes on team `teamId`, in deck order. */
export function membersOf(
  ws: Pick<Workspace, "panes">,
  teamId: string,
): Pane[] {
  let index = rosters.get(ws.panes);
  if (!index) {
    index = new Map();
    for (const pane of ws.panes) {
      const id = pane.team.teamId;
      const group = index.get(id);
      if (group) group.push(pane);
      else index.set(id, [pane]);
    }
    rosters.set(ws.panes, index);
  }
  // Existing callers own the returned list, never the cached roster.
  return index.get(teamId)?.slice() ?? [];
}

/** Every team id the deck holds, across workspaces — what a fresh id
 * must not repeat. */
export function teamIdsOf(workspaces: readonly Pick<Workspace, "teams">[]): Set<string> {
  return new Set(workspaces.flatMap((ws) => teamsOf(ws).map((team) => team.id)));
}
