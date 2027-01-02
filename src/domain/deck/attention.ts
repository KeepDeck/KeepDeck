/**
 * Who is blocked on the person, across the deck — the rule behind the
 * bell's "Needs you" list, and what any other surface (a command, an
 * agent asking "who waits on me") would ask. Words are not here; the
 * presentation says them.
 *
 * A pane counts when its agent's state needs a person (`needsPerson`) and
 * it has a process to answer (an idle pane's last "waiting" is not a
 * request); its row leads to its team's card. Order: louder first (failed
 * before waiting), then the longest blocked.
 */
import { bySeverity, needsPerson, type PaneActivity } from "../status";
import type { Pane } from "./panes";
import { teamOfPane } from "./teams/collection";
import type { Team } from "./teams/model";
import type { Project } from "./projects";

export interface BlockedAgent {
  project: Project;
  pane: Pane;
  /** The pane's place in its project — its display title numbers by it. */
  index: number;
  team: Team;
  activity: PaneActivity;
  /** When it became blocked. */
  since: number;
}

function sinceOf(activity: PaneActivity): number {
  return "since" in activity ? activity.since : activity.at;
}

export function blockedAgents(
  projects: readonly Project[],
  activities: ReadonlyMap<string, PaneActivity>,
): BlockedAgent[] {
  const found: BlockedAgent[] = [];
  for (const project of projects) {
    project.panes.forEach((pane, index) => {
      const activity = activities.get(pane.id);
      if (!activity || !needsPerson(activity.state) || pane.idle) return;
      found.push({ project, pane, index, team: teamOfPane(project, pane), activity, since: sinceOf(activity) });
    });
  }
  return found.sort(
    (a, b) => bySeverity(a.activity.state, b.activity.state) || a.since - b.since,
  );
}
