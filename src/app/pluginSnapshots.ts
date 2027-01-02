import { isJsonRecord, type ProjectPlace, type TeamSnapshot, type ProjectSnapshot } from "@keepdeck/plugin-api";
import {
  membersOf,
  paneBranch,
  paneExecutionCwd,
  sameDirectory,
  teamOfPane,
  teamsOf,
  type Pane,
  type Team,
  type Project,
} from "../domain/deck";
import type { LaunchPlace } from "../ipc/generated/lifecycle/LaunchPlace";
import type { StartProject } from "../ipc/generated/lifecycle/StartProject";

/**
 * Project a deck project into the serializable snapshot plugins see.
 * Deliberately lossy: runtime-only concerns (dormancy, provisioning, session
 * bindings, extras) are the host's business — a plugin gets identity and
 * location, the same data that would cross the external tier's RPC boundary.
 */
export function toProjectSnapshot(project: Project): ProjectSnapshot {
  const home = homeOf(project);
  return {
    id: project.id,
    instance: project.instance,
    name: project.name,
    ...(home !== undefined && { cwd: home }),
    panes: project.panes.map((pane) => toPaneSnapshot(project, pane)),
    teams: teamsOf(project).map(toTeamSnapshot),
  };
}

/** What stands for the project as a whole: its folder, while it has one
 * only. Of several none is taken for the rest. Plugins are shown it, and
 * given it to read. */
export function homeOf({ folders }: Project): string | undefined {
  return folders.length === 1 ? folders[0].path : undefined;
}

function toPaneSnapshot(project: Project, pane: Pane) {
  const home = homeOf(project);
  const atHome = (path: string) => home !== undefined && sameDirectory(path, home);
  const cwd = paneExecutionCwd(project, pane);
  const team = teamOfPane(project, pane);
  const target = team.location;
  const showCwd = cwd !== null && (
    !atHome(cwd) ||
    (target.kind === "attached" && !sameDirectory(cwd, target.cwd))
  );
  // When a team returns to the project's folder, dock tabs need a path to
  // follow from a member who stayed outside it to a new start inside it.
  const showHome = !showCwd && pane.start?.kind === "fixed" &&
    target.kind === "attached" &&
    membersOf(project, team.id).some(
      ({ start }) => start?.kind === "fixed" && !atHome(start.cwd),
    );
  const branch = paneBranch(project, pane);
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

/** Every directory of the project, each once: its folder's, else its team's,
 * else its pane's. Folders come last, as the tabs list them. The id carries
 * the attachment itself for the lifecycle to check (`placeOf`). */
export function toProjectPlaces(project: Project, attached: StartProject | undefined): ProjectPlace[] {
  if (attached?.instance !== project.instance) return [];
  const place = (cwd: string, at: LaunchPlace["at"], branch?: string): ProjectPlace => ({
    id: JSON.stringify({ instance: project.instance, at } satisfies LaunchPlace), cwd, ...(branch !== undefined && { branch }),
  });
  const folders = project.folders.flatMap(({ id }) => {
    const at = attached.folders[id];
    return at ? [place(at.cwd, { kind: "folder", id, assignedAt: at.assignedAt })] : [];
  });
  const teams = teamsOf(project).flatMap(({ id, location }) => {
    const at = attached.teams[id];
    return at && location.kind === "attached" ? [place(at.cwd, { kind: "team", id, assignedAt: at.assignedAt }, location.branch)] : [];
  });
  const panes = project.panes.flatMap((pane) => {
    const cwd = paneExecutionCwd(project, pane);
    return cwd === null ? [] : [place(cwd, { kind: "pane", id: pane.id }, paneBranch(project, pane))];
  });
  const taken = new Set(folders.map(({ cwd }) => cwd));
  const others = [...teams, ...panes].filter(({ cwd }) => !taken.has(cwd) && taken.add(cwd));
  return [...others, ...folders];
}

/** The attachment a place's id names, or null when it names none. */
export function placeOf(id: string): LaunchPlace | null {
  let named: unknown;
  try {
    named = JSON.parse(id);
  } catch {
    return null;
  }
  return isPlace(named) ? named : null;
}

function isPlace(value: unknown): value is LaunchPlace {
  if (!isJsonRecord(value) || typeof value.instance !== "string" || !isJsonRecord(value.at)) return false;
  const { kind, id, assignedAt } = value.at;
  return typeof id === "string" && (kind === "pane" || ((kind === "folder" || kind === "team") && typeof assignedAt === "number"));
}
