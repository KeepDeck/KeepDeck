import { teamNameKey, teamNameOf, type Project } from "../deck";

/**
 * Every team running in this project, in the order its panes appear.
 *
 * A project holds as many as it is given. `Pane.team` is per pane and
 * nothing in the model ever said otherwise — the SURFACE used to assume one,
 * naming the first it found, and that assumption was mine rather than
 * anybody's requirement. Roles are unique per team, not per project, so
 * `lead@api` and `lead@web` are two members of two teams and always were.
 *
 * Names are compared case-insensitively for the same reason roles are — the
 * person who typed "API" means the team they called "api" — but each is
 * returned as it was first written, because that is what they will read.
 */
export function teamNamesIn(project: Project): string[] {
  const seen = new Set<string>();
  const names: string[] = [];
  for (const pane of project.panes) {
    const name = teamNameOf(project, pane);
    const key = teamNameKey(name);
    if (seen.has(key)) continue;
    seen.add(key);
    names.push(name);
  }
  return names;
}
