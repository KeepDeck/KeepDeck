import type { TeamSnapshot, WorkspaceSnapshot } from "@keepdeck/plugin-api";
import {
  membersOf,
  paneBranch,
  paneExecutionCwd,
  sameDirectory,
  teamOfPane,
  teamsOf,
  type Pane,
  type Team,
  type Workspace,
} from "../domain/deck";

/**
 * Project a deck workspace into the serializable snapshot plugins see.
 * Deliberately lossy: runtime-only concerns (dormancy, provisioning, session
 * bindings, extras) are the host's business — a plugin gets identity and
 * location, the same data that would cross the external tier's RPC boundary.
 */
export function toWorkspaceSnapshot(ws: Workspace): WorkspaceSnapshot {
  const home = homeOf(ws);
  return {
    id: ws.id,
    instance: ws.instance,
    name: ws.name,
    ...(home !== undefined && { cwd: home }),
    panes: ws.panes.map((pane) => toPaneSnapshot(ws, pane)),
    teams: teamsOf(ws).map(toTeamSnapshot),
  };
}

/** What stands for the project as a whole: its folder, while it has one
 * only. Of several none is taken for the rest. Plugins are shown it, and
 * given it to read. */
export function homeOf({ folders }: Workspace): string | undefined {
  return folders.length === 1 ? folders[0].path : undefined;
}

function toPaneSnapshot(ws: Workspace, pane: Pane) {
  const home = homeOf(ws);
  const atHome = (path: string) => home !== undefined && sameDirectory(path, home);
  const cwd = paneExecutionCwd(ws, pane);
  const team = teamOfPane(ws, pane);
  const target = team.location;
  const showCwd = cwd !== null && (
    !atHome(cwd) ||
    (target.kind === "attached" && !sameDirectory(cwd, target.cwd))
  );
  // When a team returns to the project's folder, dock tabs need a path to
  // follow from a member who stayed outside it to a new start inside it.
  const showHome = !showCwd && pane.start?.kind === "fixed" &&
    target.kind === "attached" &&
    membersOf(ws, team.id).some(
      ({ start }) => start?.kind === "fixed" && !atHome(start.cwd),
    );
  const branch = paneBranch(ws, pane);
  return {
    id: pane.id,
    // The same precedence the pane header renders: manual name, auto title,
    // then the bare id — a plugin should never see a nameless pane.
    name: pane.name ?? pane.autoTitle ?? pane.id,
    ...(showCwd ? { cwd } : showHome && home !== undefined ? { cwd: home } : {}),
    ...(branch !== undefined && { branch }),
    agentType: pane.agentType,
    team: pane.team.teamId,
    role: pane.team.role,
  };
}

/** A team as facts: where it runs and on what. Sparse like a pane — no
 * directory while the create is in flight, and then the branch it is
 * heading for is the one it will have. */
function toTeamSnapshot(team: Team): TeamSnapshot {
  const location = team.location;
  const cwd = location.kind === "attached" ? location.cwd : undefined;
  const branch = location.kind === "attached" ? location.branch : location.intent.branch;
  return {
    id: team.id,
    name: team.name,
    ...(cwd !== undefined && { cwd }),
    ...(branch !== undefined && { branch }),
  };
}
