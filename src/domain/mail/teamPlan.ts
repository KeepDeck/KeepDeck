import { teamNameKey, teamNameOf, type Workspace } from "../deck";

/**
 * Every team running in this workspace, in the order its panes appear.
 *
 * A workspace holds as many as it is given. `Pane.team` is per pane and
 * nothing in the model ever said otherwise — the SURFACE used to assume one,
 * naming the first it found, and that assumption was mine rather than
 * anybody's requirement. Roles are unique per team, not per workspace, so
 * `lead@api` and `lead@web` are two members of two teams and always were.
 *
 * Names are compared case-insensitively for the same reason roles are — the
 * person who typed "API" means the team they called "api" — but each is
 * returned as it was first written, because that is what they will read.
 */
export function teamNamesIn(workspace: Workspace): string[] {
  const seen = new Set<string>();
  const names: string[] = [];
  for (const pane of workspace.panes) {
    const name = teamNameOf(workspace, pane);
    const key = teamNameKey(name);
    if (seen.has(key)) continue;
    seen.add(key);
    names.push(name);
  }
  return names;
}
