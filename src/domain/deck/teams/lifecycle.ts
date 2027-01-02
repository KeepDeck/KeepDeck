/**
 * A team's life: born with a directory (or a create heading for one),
 * renamed, joined and left, dissolved.
 *
 * Every transform is pure and total — an unknown project, team or pane,
 * and a change the rules refuse, leave the list untouched and return the
 * SAME array. The refusals are also asked as questions ([`teamNameTaken`])
 * so a surface can say WHY before it dispatches; the transform still refuses
 * on its own, because an agent driving a command reads no surface.
 *
 * What a transform here does NOT do: touch a directory on disk, end an
 * agent, or judge whether a directory is free. Who holds a folder is the
 * lifecycle machine's to know; it refuses a held place before a team is
 * ever written here.
 */
import { MAX_PANES } from "../layout";
import type { PaneTeam } from "../panes/model";
import type { Project } from "../projects";
import { startAt } from "../roots";
import { findTeam, findTeamByName, membersOf, teamsOf } from "./collection";
import { autoTeamName, type Team, type TeamLocation, type TeamSource } from "./model";
import { mapProjectTeams, setMembership } from "./transforms";

/**
 * The auto name for a team in `project`: "Team N" for the first N, counting on
 * from how many teams the project has, that no other team there holds.
 * Read from the names, never from ids: an id is a random token and says
 * nothing about how many teams came before. `except` is a team being
 * renamed, whose own name does not count against it.
 */
export function nextAutoTeamName(project: Project, except?: string): string {
  let n = teamsOf(project).filter((team) => team.id !== except).length + 1;
  while (teamNameTaken(project, autoTeamName(n), except)) n += 1;
  return autoTeamName(n);
}

/** Whether `name` is held by a team in the project other than `except`. */
export function teamNameTaken(
  project: Project,
  name: string,
  except?: string,
): boolean {
  const holder = findTeamByName(project, name);
  return holder !== undefined && holder.id !== except;
}

/**
 * Create a team that owns (or is about to own) a directory — the deck's
 * write of a team the lifecycle machine has already given its id and its
 * place. Refused, with the SAME array back: an id already in use, a name
 * some team holds (by key), or a blank name — the person is told by
 * [`teamNameTaken`] before ever reaching this.
 */
export function createTeam(
  projects: Project[],
  projectId: string,
  team: Team & { location: TeamLocation },
): Project[] {
  const project = projects.find((candidate) => candidate.id === projectId);
  if (!project) return projects;
  if (!team.name.trim()) return projects;
  if (findTeam(project, team.id) || teamNameTaken(project, team.name)) return projects;
  return mapProjectTeams(projects, projectId, (teams) => [...teams, team]);
}

/** The team's background worktree create landed: pin it to the created
 * directory, and to the project folder it was made from when that is
 * proven, and drop the card. SAME array for a gone team or one that was not
 * provisioning. */
export function resolveTeamProvisioning(
  projects: Project[],
  projectId: string,
  teamId: string,
  { source, ...worktree }: { cwd: string; branch: string; source?: TeamSource | null },
): Project[] {
  const project = projects.find((candidate) => candidate.id === projectId);
  const team = project ? findTeam(project, teamId) : undefined;
  if (!team || team.location.kind !== "provisioning") return projects;
  const location: TeamLocation = { kind: "attached", ...worktree };
  return projects.map((row) => row.id !== projectId ? row : {
    ...row,
    teams: row.teams?.map((candidate) => candidate.id === teamId ? { ...candidate, location, source: source ?? null } : candidate),
    panes: row.panes.map((pane) => pane.team.teamId === teamId && pane.start?.kind === "pending"
      ? { ...pane, start: startAt(location) }
      : pane),
  });
}

/** Record why a team's worktree create failed — the card flips to failed —
 * or clear it (`null`) when a Retry starts. SAME array for a gone or
 * non-provisioning team and when the error already equals the target. */
export function setTeamProvisioningError(
  projects: Project[],
  projectId: string,
  teamId: string,
  error: string | null,
): Project[] {
  const project = projects.find((candidate) => candidate.id === projectId);
  const team = project ? findTeam(project, teamId) : undefined;
  const card = team?.location.kind === "provisioning" ? team.location : null;
  if (!card || (card.error ?? null) === error) return projects;
  const { error: _old, ...rest } = card;
  return mapProjectTeams(projects, projectId, (teams) =>
    teams.map((candidate) =>
      candidate.id === teamId
        ? { ...candidate, location: error === null ? rest : { ...rest, error } }
        : candidate,
    ),
  );
}

/** Rename a team. Panes are not touched — they hold the id. An empty name
 * reverts to [`autoTeamName`], the reset-on-empty contract `projectName`
 * has; a name another team holds is refused with the SAME array. */
export function renameTeam(
  projects: Project[],
  projectId: string,
  teamId: string,
  name: string,
): Project[] {
  const project = projects.find((candidate) => candidate.id === projectId);
  const team = project ? findTeam(project, teamId) : undefined;
  if (!project || !team) return projects;
  const next = name.trim() || nextAutoTeamName(project, teamId);
  if (next === team.name) return projects;
  if (teamNameTaken(project, next, teamId)) return projects;
  return mapProjectTeams(projects, projectId, (teams) =>
    teams.map((candidate) =>
      candidate.id === teamId ? { ...candidate, name: next } : candidate,
    ),
  );
}

/**
 * Settle a team's roster in ONE step: its name, and each member's role.
 *
 * The one write a roster change makes — `team.role`, through the deck's
 * owner, settles a whole roster here — so two members swapping roles never
 * pass through a moment in which one address is held twice, and a rename
 * never goes through a pane: the name is an address, the id is the key,
 * and no member moves for it.
 *
 * Refused, with the SAME array: a gone team; a blank name, or one another
 * team holds; a pane not on this team, listed twice, or one of the team's
 * members the roster leaves out — an agent runs where its team runs, so
 * nobody comes off a team here (ending one is the close flow's); a blank
 * role. Who holds which address, and the roster's SHAPE, are the role
 * catalog's, in Rust, judged by the deck's owner in the step that writes
 * this — its only writer. A roster that changes nothing answers the SAME
 * array too.
 */
export function settleRoster(
  projects: Project[],
  projectId: string,
  teamId: string,
  name: string,
  members: readonly { paneId: string; role: string; roleId: string | null }[],
): Project[] {
  const project = projects.find((candidate) => candidate.id === projectId);
  const team = project ? findTeam(project, teamId) : undefined;
  if (!project || !team) return projects;
  const next = name.trim();
  if (!next || teamNameTaken(project, next, teamId)) return projects;
  const roster = membersOf(project, teamId);
  if (roster.length !== members.length) return projects;
  const seatOf = new Map<string, PaneTeam>();
  for (const member of members) {
    const address = member.role.trim();
    if (!address) return projects;
    if (seatOf.has(member.paneId)) return projects;
    if (!roster.some((pane) => pane.id === member.paneId)) return projects;
    seatOf.set(member.paneId, { teamId, role: address, roleId: member.roleId });
  }
  const moves = (pane: { id: string; team: PaneTeam }) => {
    const seat = seatOf.get(pane.id);
    return seat !== undefined && (pane.team.role !== seat.role || pane.team.roleId !== seat.roleId);
  };
  const rolesChange = roster.some(moves);
  if (next === team.name && !rolesChange) return projects;
  const renamed =
    next === team.name
      ? projects
      : mapProjectTeams(projects, projectId, (teams) =>
          teams.map((candidate) =>
            candidate.id === teamId ? { ...candidate, name: next } : candidate,
          ),
        );
  if (!rolesChange) return renamed;
  return renamed.map((candidate) =>
    candidate.id !== projectId
      ? candidate
      : {
          ...candidate,
          panes: candidate.panes.map((pane) => {
            const seat = seatOf.get(pane.id);
            return seat === undefined || !moves(pane) ? pane : { ...pane, team: seat };
          }),
        },
  );
}

/**
 * Put a pane on team `teamId` under `role`, the role `roleId` names on that
 * place when it names one — the landing's write, when a pane arrives on a
 * team. Refused, with the SAME array: a gone team, a blank role, or a team
 * already at the cap — the cap (MAX_PANES) is the team's, the deck's rule
 * of how many agents one team holds. Who may hold `role` there is the role
 * catalog's, judged by the deck's owner in the step that writes this — its
 * only writer.
 * There is no leaving: an agent runs where its team runs, so a pane comes
 * off a team only by closing.
 */
export function joinTeam(
  projects: Project[],
  projectId: string,
  paneId: string,
  teamId: string,
  role: string,
  roleId: string | null,
): Project[] {
  const project = projects.find((candidate) => candidate.id === projectId);
  const team = project ? findTeam(project, teamId) : undefined;
  const pane = project?.panes.find((candidate) => candidate.id === paneId);
  if (!project || !team || !pane) return projects;
  const address = role.trim();
  if (!address) return projects;
  const alreadyOn = pane.team.teamId === teamId;
  if (!alreadyOn && membersOf(project, teamId).length >= MAX_PANES) return projects;
  return setMembership(projects, projectId, paneId, { teamId, role: address, roleId }, alreadyOn ? pane.start : startAt(team.location));
}

/**
 * Remove a team that has nobody on it. A team with members is refused with
 * the SAME array: dissolving one goes through the close flow, which ends or
 * releases the members first and asks about the directory — the two
 * decisions this transform must never make on its own.
 */
export function dissolveTeam(
  projects: Project[],
  projectId: string,
  teamId: string,
): Project[] {
  const project = projects.find((candidate) => candidate.id === projectId);
  if (!project || !findTeam(project, teamId) || membersOf(project, teamId).length > 0) {
    return projects;
  }
  return mapProjectTeams(projects, projectId, (teams) =>
    teams.filter((candidate) => candidate.id !== teamId),
  );
}
