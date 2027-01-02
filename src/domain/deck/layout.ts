import { teamFullMessage } from "./placementRefusals";
import { membersOf } from "./teams/collection";
import type { Project } from "./projects";

/** Max agents ONE TEAM holds at once — a hard product cap, measured where
 * a pane joins a team. A project holds as many teams as it likes. */
export const MAX_PANES = 16;

/** The error thrown when a pane can't join because its team is at
 * `MAX_PANES` — one string for every add/fork/resume seam that guards the
 * cap. The wording lives with the other refusals; the cap lives here, with
 * the rules that measure a team against it. */
export const TEAM_FULL_MESSAGE = teamFullMessage(MAX_PANES);

/** Whether `teamId` already holds `MAX_PANES` agents — the one cap rule, for
 * the doors that offer a member and the seam that lands one. `except` is a
 * pane already counted that is moving rather than joining. */
export function teamFull(
  project: Pick<Project, "panes">,
  teamId: string,
  except?: string,
): boolean {
  return !teamTakes(project, teamId, 1, except);
}

/** Whether `teamId` has room for `count` more agents — members landing
 * together counted as one landing. */
export function teamTakes(
  project: Pick<Project, "panes">,
  teamId: string,
  count: number,
  except?: string,
): boolean {
  return membersOf(project, teamId).filter((member) => member.id !== except).length + count <= MAX_PANES;
}

/** Why no member can be added to `teamId`, in the words every door says it
 * with — or null when one can. */
export function memberRefusal(project: Pick<Project, "panes">, teamId: string): string | null {
  return teamFull(project, teamId) ? TEAM_FULL_MESSAGE : null;
}
