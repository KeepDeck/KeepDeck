/**
 * Fixture help for tests that speak of membership by NAME — the way a
 * fixture reads best — against a model where a pane holds a team id and a
 * team is an object with a directory.
 *
 * A fixture writes `named: { name, role }` on a pane; [`resolveNamedPanes`]
 * turns those into the project's teams and the panes' ids. A team the
 * fixture names for the first time is minted HERE, on the one folder —
 * the fixture's own doing, never the deck's: the deck has no way from a
 * name to a team, and never makes one from a name.
 */
import type { Pane } from "../panes/model";
import type { Project } from "../projects";
import { findTeamByName, teamIdsOf } from "./collection";
import type { Team } from "./model";

/** A pane as a fixture spells it: membership by name, resolved later — or
 * none, for a pane on the project's root team. */
export type NamedPane = SeatedPane & { named?: { name: string; role: string } };

/** The project with every `named` membership applied in pane order and
 * the fixture-only field stripped — the shape the deck actually holds; a
 * pane that names none sits on the root team (`seatOnRoot`). */
export function resolveNamedPanes(project: Omit<Project, "panes"> & { panes: readonly NamedPane[] }): Project {
  const teams = [...(project.teams ?? [])];
  const panes = project.panes.map(({ named, ...pane }): SeatedPane => {
    if (!named) return pane;
    let team = findTeamByName({ teams }, named.name);
    if (!team) {
      team = { id: testTeamId(teamIdsOf([{ teams }])), name: named.name, location: { kind: "attached", cwd: project.folders[0].path } };
      teams.push(team);
    }
    return { ...pane, team: { teamId: team.id, role: named.role, roleId: null } };
  });
  return seatOnRoot({ ...project, ...(teams.length > 0 && { teams }), panes });
}

/** A pane as a fixture spells it: a seat of its own, or none to mean its
 * project's root team. */
export type SeatedPane = Omit<Pane, "team"> & Partial<Pick<Pane, "team">>;

/** The fixture's project in the shape every deck holds — every agent on a
 * team: a pane that names no seat sits on the project's root team,
 * `root-<id>` in its own folder, under the pane's own id. The root team is
 * added only when a pane needs it, so a case that counts teams counts its
 * own. */
export function seatOnRoot(project: Omit<Project, "panes"> & { panes: readonly SeatedPane[] }): Project {
  const root: Team = { id: `root-${project.id}`, name: project.name, location: { kind: "attached", cwd: project.folders[0].path } };
  const unseated = project.panes.some((pane) => pane.team === undefined);
  return {
    ...project,
    ...(unseated && { teams: [root, ...(project.teams ?? [])] }),
    panes: project.panes.map((pane) => ({ ...pane, team: pane.team ?? { teamId: root.id, role: pane.id, roleId: null } })),
  };
}

/** A predictable team id for tests: the first `team-N` the deck does not
 * hold. The app mints random ones (`mintTeamId`); a test names what it
 * asserts. */
export function testTeamId(taken: ReadonlySet<string>): string {
  let n = 1;
  while (taken.has(`team-${n}`)) n += 1;
  return `team-${n}`;
}
