/**
 * Which DIRECTORIES the deck touches — the projections from panes to paths.
 *
 * One question, four answers to it: where a pane runs, how many run in one
 * place, which places a project occupies, and which places the app watches.
 * Everything KeepDeck plants in a working directory, and every git observation
 * it makes, keys off this — so it has a home of its own rather than sharing
 * one with project membership and pane state transitions, which change for
 * entirely different reasons.
 */
// Leaves only, never the panes barrel: the lifecycle predicates read
// `panePlacement` from here, and a barrel that re-exports them would close
// the loop.
import type { Pane } from "./panes/model";
import { findTeam, teamOfPane, teamsOf } from "./teams/collection";
import { sameDirectory } from "./teams/claims";
import type { Team, TeamLocation, TeamProvisioning } from "./teams/model";
import type { Project } from "./projects";

/** The project half a placement is read from. `teams` is sparse on the
 * model. */
type TeamOwner = Pick<Project, "teams">;

/** Snapshot the location written by AddTeam, AddPane, MovePane or SettleTeam. */
export function startAt(at: TeamLocation): NonNullable<Pane["start"]> {
  return at.kind === "attached"
    ? { kind: "fixed", cwd: at.cwd, ...(at.branch !== undefined && { branch: at.branch }) }
    : { kind: "pending" };
}

export function startFromTeam(project: Project, pane: Pane): Pane["start"] {
  const at = findTeam(project, pane.team.teamId)?.location;
  return at && startAt(at);
}

type Placement = TeamLocation | { kind: "unresolved" };

/** Older decks have only the team location. A saved start belongs to the
 * pane, including the local client of a remote agent. */
export function panePlacement(project: TeamOwner, pane: Pane): Placement {
  const start = pane.start;
  if (start?.kind === "fixed") return { kind: "attached", cwd: start.cwd, branch: start.branch };
  if (start?.kind === "unresolved") return { kind: "unresolved" };
  const at = teamOfPane(project, pane).location;
  return start?.kind === "pending" && at.kind !== "provisioning" ? { kind: "unresolved" } : at;
}

export function paneExecutionCwd(project: TeamOwner, pane: Pane): string | null {
  return placedAt(panePlacement(project, pane));
}

/** The directory of a placement, once it is there. */
function placedAt(location: Placement): string | null {
  return location.kind === "attached" ? location.cwd : null;
}

/** Where to ask what an agent offers a team: its directory, or the
 * repository its worktree is made from. Not where its panes run. */
export function teamFolder({ location }: Pick<Team, "location">): string {
  return location.kind === "attached" ? location.cwd : location.intent.repo;
}

export function paneBranch(project: TeamOwner, pane: Pane): string | undefined {
  const location = panePlacement(project, pane);
  return location.kind === "attached" ? location.branch : undefined;
}

/** The card a pane wears while its team's directory is being created, or
 * null when there is no create in flight. What a surface that draws the
 * card asks. */
export function paneProvisioning(
  project: TeamOwner,
  pane: Pane,
): TeamProvisioning | null {
  const location = panePlacement(project, pane);
  return location.kind === "provisioning" ? location : null;
}

/** A pane's local start outside every project folder. */
export function paneWorktree(
  project: Pick<Project, "folders" | "teams">,
  pane: Pane,
): { cwd: string; branch?: string } | null {
  const location = panePlacement(project, pane);
  if (location.kind !== "attached") return null;
  if (project.folders.some(({ path }) => sameDirectory(path, location.cwd))) return null;
  return location.branch !== undefined
    ? { cwd: location.cwd, branch: location.branch }
    : { cwd: location.cwd };
}

/** The project's pane spawn cwds, deduped: worktree roots and project
 * folders alike — wherever a CLI actually starts. Skills staging arms
 * each of these with codex's skill links in `.agents/skills`. A pane whose
 * worktree is still being created has nowhere to arm yet, and answers
 * nothing. */
export function skillRootsOf(project: Project): string[] {
  return [
    ...new Set([
      ...project.panes.flatMap((pane) => {
        const cwd = paneExecutionCwd(project, pane);
        return cwd === null ? [] : [cwd];
      }),
      // A TEAM claims the directory it RUNS in whether or not it currently
      // holds members: a team is born empty, and a team that shares a
      // directory outlives the close of its neighbour. Deriving this from
      // panes alone let the sweep strip the plantings out of a directory a
      // live team was still working in. A create still heading for a
      // directory claims nothing — there is no directory yet to plant into.
      ...teamsOf(project).flatMap((team) =>
        team.location.kind === "attached" ? [team.location.cwd] : [],
      ),
    ]),
  ];
}

/** The distinct folders the deck's panes run in, across every project —
 * the folders something is still planted in, or watched for. */
export function paneFolders(projects: readonly Project[]): Set<string> {
  const paths = new Set<string>();
  for (const project of projects) {
    for (const pane of project.panes) {
      const path = paneExecutionCwd(project, pane);
      if (path) paths.add(path);
    }
  }
  return paths;
}

/** The distinct effective directories whose git HEAD the app may observe for
 * pane-header branch badges: the folders panes run in. */
export function gitWatchPaths(projects: Project[]): Set<string> {
  return paneFolders(projects);
}

/**
 * The project's DIRECTORIES — where a session counts as "ran here": every
 * project folder plus the folders its current panes run in
 * (worktree roots included). `worktreeBaseDir` is deliberately NOT a
 * source: it is only a suggestion of where panes' worktrees may land, and
 * a pane's worktree can live anywhere — deriving folders from the base
 * root would claim every sibling worktree ever created under it.
 *
 * The set is exactly what its two sources say, no prefix logic anywhere:
 * `/wt/kd-KeepDeck-1` and `/wt/kd-KeepDeck-12` share a base and a stem and
 * are still two different folders.
 */
export function projectDirectories(
  project: Pick<Project, "folders" | "teams" | "panes">,
): ReadonlySet<string> {
  const dirs = new Set(project.folders.map(({ path }) => path));
  for (const pane of project.panes) {
    const path = paneExecutionCwd(project, pane);
    if (path) dirs.add(path);
  }
  return dirs;
}
