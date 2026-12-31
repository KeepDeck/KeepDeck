/**
 * Which DIRECTORIES the deck touches — the projections from panes to paths.
 *
 * One question, four answers to it: where a pane runs, how many run in one
 * place, which places a workspace occupies, and which places the app watches.
 * Everything KeepDeck plants in a working directory, and every git observation
 * it makes, keys off this — so it has a home of its own rather than sharing
 * one with workspace membership and pane state transitions, which change for
 * entirely different reasons.
 */
// Leaves only, never the panes barrel: the lifecycle predicates read
// `panePlacement` from here, and a barrel that re-exports them would close
// the loop.
import type { Pane } from "./panes/model";
import { findTeam, teamOfPane, teamsOf } from "./teams/collection";
import { sameDirectory } from "./teams/claims";
import type { Team, TeamLocation, TeamProvisioning } from "./teams/model";
import type { Workspace } from "./workspaces";

/** The workspace half the projections read: its own directory and its
 * teams. `teams` is sparse on the model, so a bare `{ cwd }` still fits. */
export type DirectoryOwner = Pick<Workspace, "cwd" | "teams">;

/** Snapshot the location written by AddTeam, AddPane, MovePane or SettleTeam. */
export function startAt(at: TeamLocation): NonNullable<Pane["start"]> {
  return at.kind === "attached"
    ? { kind: "fixed", cwd: at.cwd, ...(at.branch !== undefined && { branch: at.branch }) }
    : { kind: "pending" };
}

export function startFromTeam(ws: Workspace, pane: Pane): Pane["start"] {
  const at = findTeam(ws, pane.team.teamId)?.location;
  return at && startAt(at);
}

type Placement = TeamLocation | { kind: "unresolved" };

/** Older decks have only the team location. A saved start belongs to the
 * pane, including the local client of a remote agent. */
export function panePlacement(ws: Pick<DirectoryOwner, "teams">, pane: Pane): Placement {
  const start = pane.start;
  if (start?.kind === "fixed") return { kind: "attached", cwd: start.cwd, branch: start.branch };
  if (start?.kind === "unresolved") return { kind: "unresolved" };
  const at = teamOfPane(ws, pane).location;
  return start?.kind === "pending" && at.kind !== "provisioning" ? { kind: "unresolved" } : at;
}

export function paneExecutionCwd(ws: DirectoryOwner, pane: Pane): string | null {
  return placedAt(panePlacement(ws, pane));
}

/** The directory of a placement, once it is there. */
function placedAt(location: Placement): string | null {
  return location.kind === "attached" ? location.cwd : null;
}

/** Where to ask what an agent offers a team: its directory, or the
 * workspace's while the team has none. Not where its panes run. */
export function teamFolder(ws: Pick<Workspace, "cwd">, team: Team): string {
  return placedAt(team.location) ?? ws.cwd;
}

export function paneBranch(ws: DirectoryOwner, pane: Pane): string | undefined {
  const location = panePlacement(ws, pane);
  return location.kind === "attached" ? location.branch : undefined;
}

/** The card a pane wears while its team's directory is being created, or
 * null when there is no create in flight. What a surface that draws the
 * card asks. */
export function paneProvisioning(
  ws: Pick<DirectoryOwner, "teams">,
  pane: Pane,
): TeamProvisioning | null {
  const location = panePlacement(ws, pane);
  return location.kind === "provisioning" ? location : null;
}

/** A pane's local start outside the workspace root. */
export function paneWorktree(
  ws: DirectoryOwner,
  pane: Pane,
): { cwd: string; branch?: string } | null {
  const location = panePlacement(ws, pane);
  if (location.kind !== "attached") return null;
  if (sameDirectory(location.cwd, ws.cwd)) return null;
  return location.branch !== undefined
    ? { cwd: location.cwd, branch: location.branch }
    : { cwd: location.cwd };
}

/** The workspace's pane spawn cwds, deduped: worktree roots and the
 * workspace cwd alike — wherever a CLI actually starts. Skills staging arms
 * each of these with codex's skill links in `.agents/skills`. A pane whose
 * worktree is still being created has nowhere to arm yet, and answers
 * nothing rather than the workspace cwd. */
export function skillRootsOf(ws: Workspace): string[] {
  return [
    ...new Set([
      ...ws.panes.flatMap((pane) => {
        const cwd = paneExecutionCwd(ws, pane);
        return cwd === null ? [] : [cwd];
      }),
      // A TEAM claims the directory it RUNS in whether or not it currently
      // holds members: a team is born empty, and a team that shares a
      // directory outlives the close of its neighbour. Deriving this from
      // panes alone let the sweep strip the plantings out of a directory a
      // live team was still working in. A create still heading for a
      // directory claims nothing — there is no directory yet to plant into.
      ...teamsOf(ws).flatMap((team) =>
        team.location.kind === "attached" ? [team.location.cwd] : [],
      ),
    ]),
  ];
}

/** The distinct folders the deck's panes run in, across every workspace —
 * the folders something is still planted in, or watched for. */
export function paneFolders(workspaces: readonly Workspace[]): Set<string> {
  const paths = new Set<string>();
  for (const ws of workspaces) {
    for (const pane of ws.panes) {
      const path = paneExecutionCwd(ws, pane);
      if (path) paths.add(path);
    }
  }
  return paths;
}

/** The distinct effective directories whose git HEAD the app may observe for
 * pane-header branch badges: the folders panes run in. */
export function gitWatchPaths(workspaces: Workspace[]): Set<string> {
  return paneFolders(workspaces);
}

/**
 * The workspace's DIRECTORIES — where a session counts as "ran here": the
 * workspace's own folder plus the folders its current panes run in
 * (worktree roots included). `worktreeBaseDir` is deliberately NOT a
 * source: it is only a suggestion of where panes' worktrees may land, and
 * a pane's worktree can live anywhere — deriving folders from the base
 * root would claim every sibling worktree ever created under it.
 *
 * The set is exactly what its two sources say, no prefix logic anywhere:
 * `/wt/kd-KeepDeck-1` and `/wt/kd-KeepDeck-12` share a base and a stem and
 * are still two different folders.
 */
export function workspaceDirectories(
  ws: DirectoryOwner & { panes: Workspace["panes"] },
): ReadonlySet<string> {
  const dirs = new Set([ws.cwd]);
  for (const pane of ws.panes) {
    const path = paneExecutionCwd(ws, pane);
    if (path) dirs.add(path);
  }
  return dirs;
}
