import type { ModelChoice } from "@keepdeck/plugin-api";
import type {
  ProjectInstance,
  ProjectRef,
} from "../projectInstance";
import { sameModelChoice } from "../agents";
import type { LinkedKey } from "../lifecycle";
import { appendPane, removePane, type Pane } from "./panes";
import { suspendedAt } from "./panes/stamp";
import { normalizePath } from "./teams/claims";
import type { Team } from "./teams/model";

export interface ProjectFolder {
  id: string;
  path: string;
  identity?: string;
  gitIdentity?: { root: string; common: string; identity?: string };
  sessionOrigins?: { conversation: { agent: string; session: string }; cwd: string; otherFolderIds?: string[] }[];
}

/** A project owns its board, its teams and their agent panes, whatever
 * folders are attached to it. Each pane carries its OWN agent type — they were homogeneous only
 * while a project was created with a batch. Switching the active project
 * swaps which set the grid shows; inactive projects keep their panes (and
 * live sessions) mounted. */
export interface Project {
  /** The folders attached to it, possibly none, each found by its id or its
   * exact path. All are equal: a place in the list means nothing. */
  folders: readonly ProjectFolder[];
  /** `project-` and a random token, minted once and never handed to another
   * project (`mintProjectId`). Older decks hold `ws-N`; those stay
   * valid. */
  id: string;
  /** This run's identity of the project — minted at create and at
   * hydrate, never persisted — what a stale reference held across a close
   * is checked against. */
  readonly instance: ProjectInstance;
  name: string;
  /** The letters its mark says, when the person chose them: 1-2 characters
   * of any script ([`parseProjectMark`]). Absent = the letters are worked
   * out from the name, unique across the deck. */
  mark?: string;
  /** Base folder its new git worktrees go to; `null` when none is set. */
  worktreeBaseDir: string | null;
  /** The model each agent type was last started on here by a person, which
   * the "Add member" dialog opens on. No entry = the CLI's own settings. An
   * agent's choice leaves it alone. */
  lastModels?: Record<string, ModelChoice>;
  /** Per-plugin persisted state, one opaque slot per plugin id. The slot's
   * CONTENT is the owning plugin's business — never inspected here, like an
   * unknown `agentType` below the persistence boundary — only the bag SHAPE
   * (an id-keyed record) is ours. Lives here — not in its own document — so
   * deleting the project deletes every plugin's state for it structurally,
   * like `run`. */
  plugins?: Record<string, unknown>;
  /** Persisted keys this build does not own — written by a newer revision, or
   * RETIRED by this one (deck v5's `setup` command, whose only runner was the
   * create-time agent batch) — carried verbatim so a save round-trip never
   * strips them. A retired key lands here by simply leaving `PROJECT_KNOWN_KEYS`:
   * the value stops meaning anything and stays on disk untouched. */
  extras?: Record<string, unknown>;
  panes: Pane[];
  /** The teams running here — the objects; who is ON one is read off the
   * panes, which hold the id. Sparse: a project with no teams carries no
   * key, like `plugins`. Read through `teamsOf`. */
  teams?: Team[];
  /** Put away ([`ProjectArchived`]); absent on a project in use. */
  archived?: ProjectArchived;
}

/** What an archive could not finish, kept on its marker so boot repair
 * retries exactly that and nothing else: the panes whose process did not
 * stop, and whether taking KeepDeck's plantings back out of the project's
 * directories failed. Never present empty. */
export interface ArchiveWarnings {
  reaps: string[];
  disarm: boolean;
}

/**
 * A project put away: kept whole — its teams, panes, view, board and
 * artifacts, its id never handed to another — but not drawn, not selectable
 * and not run. ONE flag on the row, and four readings of it: the whole list
 * (identity, ownership, retention) keeps every row; navigation reads
 * [`visibleProjects`]; the run gate and the arming of directories read the
 * flag. Nothing filters the deck's list as such.
 *
 * `phase` is the commit point a crash resumes from: `"archiving"` while its
 * agents are being stopped (boot repair finishes the job), `"archived"` once
 * the stop pass has done what it could.
 */
export interface ProjectArchived {
  /** When it was put away. */
  at: string;
  phase: "archiving" | "archived";
  warnings?: ArchiveWarnings;
}

/** Apply a pane transform to the project with `id`, leaving the rest as-is.
 * Exported for the pane transforms, which are all shaped this way. */
export function mapProject(
  projects: Project[],
  id: string,
  transform: (panes: Pane[]) => Pane[],
): Project[] {
  return projects.map((project) =>
    project.id === id ? { ...project, panes: transform(project.panes) } : project,
  );
}

/** The project `id`, if present — the deck's by-id selector, so app hooks
 * don't each re-implement `projects.find((w) => w.id === …)`. */
export function findProject(
  projects: Project[],
  id: string,
): Project | undefined {
  return projects.find((w) => w.id === id);
}

/** Resolve one exact project lifetime — id AND this run's instance. */
export function findProjectByRef(
  projects: Project[],
  ref: ProjectRef,
): Project | undefined {
  const project = findProject(projects, ref.id);
  return project?.instance === ref.instance ? project : undefined;
}

/** One public id names at most one live project. */
export function projectIdsAreUnique(
  projects: readonly Project[],
): boolean {
  return new Set(projects.map((project) => project.id)).size ===
    projects.length;
}

/** The project that owns pane `paneId`, if any. */
export function findProjectOfPane(
  projects: readonly Project[],
  paneId: string,
): Project | undefined {
  return projects.find((w) => w.panes.some((p) => p.id === paneId));
}

/** The pane `paneId` of project `projectId`, if both exist. */
export function findPane(
  projects: Project[],
  projectId: string,
  paneId: string,
): Pane | undefined {
  return findProject(projects, projectId)?.panes.find((p) => p.id === paneId);
}

/** Append an already-formed agent pane (e.g. with a provisioned worktree) to one
 * project, respecting its cap. */
export function addAgentPane(
  projects: Project[],
  projectId: string,
  pane: Pane,
): Project[] {
  return mapProject(projects, projectId, (panes) => appendPane(panes, pane));
}

/** Remove an agent pane from one project. */
export function closeAgent(
  projects: Project[],
  projectId: string,
  paneId: string,
): Project[] {
  return mapProject(projects, projectId, (panes) =>
    removePane(panes, paneId),
  );
}

/** Remove a project. Its panes unmount, which tears down their PTY sessions. */
export function closeProject(projects: Project[], id: string): Project[] {
  return projects.filter((project) => project.id !== id);
}

/** One checkout of a repository, as `git worktree list` reports it — with
 * how much uncommitted work it holds. */
export interface RepoCheckout {
  /** Opaque evidence for this registration and its displayed changes. */
  selection?: string | null;
  /** Its registration when it was listed. Absent when it could not be proved:
   * no team can be started there. */
  registration?: LinkedKey | null;
  path: string;
  branch: string | null;
  head: string | null;
  detached: boolean;
  locked: boolean;
  /** Its folder is gone; only git's record of it is left. */
  prunable: boolean;
  /** Entries `git status` calls changed, ignored files aside; null when that
   * could not be asked. */
  changed: number | null;
}

/** A checkout no team holds, to remove. */
export interface UnheldRemovalRequest {
  /** The project folder it was listed from. */
  folderId: string;
  selection: string | null;
  path: string;
  /** The person agreed to lose its uncommitted work — what its confirm
   * named. Without it, a checkout found dirty when it goes stays. */
  discardDirty: boolean;
  /** Keep its commit as `refs/tags/<keepHeadAs>` before it goes — for a
   * detached checkout, whose commits no branch holds. */
  keepHeadAs?: string;
}

/** Runtime git position for a path, supplied by the app layer when available.
 * This is intentionally not pane domain state: panes own durable worktree
 * intent/branch, while current HEAD is observed at runtime. */
export interface GitPosition {
  branch?: string;
  head?: string;
}


/** Set (or, via `undefined`, delete) one plugin's opaque persisted slot in a
 * project's plugin bag. The slot's CONTENT is never inspected here — only
 * the bag shape is ours (the slot content is opaque, only the
 * bag shape is ours). Deleting the last slot drops the whole bag so the persisted
 * document stays sparse, like an emptied `run`. Returns the SAME array when
 * nothing actually changes — deleting an already-absent slot, or setting a
 * slot to the value it already holds — so a resubmit from the host-rendered
 * settings UI causes no re-render. */
export function setProjectPluginSlot(
  projects: Project[],
  projectId: string,
  pluginId: string,
  value: unknown | undefined,
): Project[] {
  const project = projects.find((w) => w.id === projectId);
  if (!project) return projects;
  if (project.plugins?.[pluginId] === value) return projects;
  return projects.map((w) => {
    if (w.id !== projectId) return w;
    if (value === undefined) {
      const { [pluginId]: _gone, ...rest } = w.plugins ?? {};
      if (Object.keys(rest).length === 0) {
        const { plugins: _empty, ...others } = w;
        return others;
      }
      return { ...w, plugins: rest };
    }
    return { ...w, plugins: { ...w.plugins, [pluginId]: value } };
  });
}

/** The folder name suggested by the create form. */
export function autoProjectName(cwd: string): string {
  return baseName(cwd) || "Project";
}

/** The longest letters a mark holds — what fits its tile. */
export const PROJECT_MARK_MAX = 2;

/** Read one or two Unicode code points from a stored mark. */
export function parseProjectMark(raw: string): { mark: string | undefined } | { refused: "mark-too-long" } {
  const mark = raw.trim();
  if (mark === "") return { mark: undefined };
  return Array.from(mark).length > PROJECT_MARK_MAX ? { refused: "mark-too-long" } : { mark };
}

/**
 * Remember what a person last started `agentType` on in one project
 * lifetime; null forgets it, for the CLI's own settings. A project replaced
 * or put away is left alone, and nothing new gives the same array.
 */
export function rememberModel(
  projects: Project[],
  ref: ProjectRef,
  agentType: string,
  choice: ModelChoice | null,
): Project[] {
  const project = findProjectByRef(projects, ref);
  if (!project || project.archived) return projects;
  const { [agentType]: before, ...others } = project.lastModels ?? {};
  if (sameModelChoice(before, choice)) return projects;
  const lastModels = choice === null ? others : { ...others, [agentType]: choice };
  const { lastModels: _before, ...rest } = project;
  const next: Project = Object.keys(lastModels).length > 0 ? { ...rest, lastModels } : rest;
  return projects.map((w) => (w === project ? next : w));
}

/** Set a pane's manual display name; an empty name clears it, reverting to the
 * auto title / derived label ([F11]). */

/** The directory containing `path`, or `""` when there is no usable parent
 * (a bare name, or a direct child of the filesystem root) — string-only, no
 * fs access. Fallback base for suggesting a worktree NEXT TO an occupied path
 * when the project has no base folder of its own. */
export function parentDir(path: string): string {
  const norm = normalizePath(path);
  const cut = norm.lastIndexOf("/");
  return cut <= 0 ? "" : norm.slice(0, cut);
}

/** The last component of `path` — the folder name a worktree path implies,
 * `""` when there is none (empty input, filesystem root). String-only, no
 * fs access. */
export function baseName(path: string): string {
  const norm = normalizePath(path);
  return norm.slice(norm.lastIndexOf("/") + 1);
}

/** `path` spelled under the home folder as `~` — `~/Projects/x` — the
 * home folder itself as `~`; any other path as it is. String-only. */
export function homeRelative(path: string, home: string | null): string {
  if (!home) return path;
  const norm = normalizePath(path);
  const base = normalizePath(home);
  if (norm === base) return "~";
  return norm.startsWith(`${base}/`) ? `~${norm.slice(base.length)}` : path;
}

// The pane→directory projections live in [`./roots`]: everything KeepDeck
// plants in a working directory keys off them, and they change for entirely
// different reasons than project membership or pane state do.

/** Where a project goes in the column: right before or right after another
 * one, named by id. A place, not an index — an index means a position in ONE
 * list, and the column a person sees and the deck's full list stop being the
 * same list the moment any project is not drawn; an id means the same row
 * in both. */
export type ProjectPlace = { before: string } | { after: string };

/** Move the project with `id` to `place`, preserving the order of the rest.
 * Returns the SAME array reference when nothing moves — an unknown id or
 * anchor, a project placed beside itself, or one already where it is asked
 * to go — so a live drag that lands on the current slot doesn't re-render. */
export function moveProject<T extends { id: string }>(
  projects: T[],
  id: string,
  place: ProjectPlace,
): T[] {
  const anchor = "before" in place ? place.before : place.after;
  const moved = projects.find((project) => project.id === id);
  if (!moved || anchor === id) return projects;
  const rest = projects.filter((project) => project.id !== id);
  const at = rest.findIndex((project) => project.id === anchor);
  if (at < 0) return projects;
  const next = [...rest];
  next.splice("before" in place ? at : at + 1, 0, moved);
  return next.every((project, i) => project === projects[i]) ? projects : next;
}

/** The places "Move up" and "Move down" take the project `id` to in a
 * column drawn in `order`: before its upper neighbour, after its lower one —
 * null at that end of the column, or for an id the column does not hold. */
export function stepPlaces(
  order: readonly string[],
  id: string,
  position?: number,
): { up: ProjectPlace | null; down: ProjectPlace | null } {
  // The strip already knows the row. An older position may name another
  // project after a move, so the id remains authoritative.
  const at = position !== undefined && order[position] === id ? position : order.indexOf(id);
  if (at < 0) return { up: null, down: null };
  return {
    up: at > 0 ? { before: order[at - 1] } : null,
    down: at < order.length - 1 ? { after: order[at + 1] } : null,
  };
}

/** The projects a person navigates — every one not archived, in deck
 * order: the strip's, the selection's. Identity, ownership and retention
 * keep reading the whole list. */
export function visibleProjects<T extends Pick<Project, "archived">>(
  projects: readonly T[],
): T[] {
  return projects.filter((project) => project.archived === undefined);
}

/** Which project to focus: keep `activeId` while it names one a person can
 * see, otherwise the first visible project — or `""` when there is none:
 * no project at all, or every one archived. */
export function resolveActiveId(projects: Project[], activeId: string): string {
  const visible = visibleProjects(projects);
  if (visible.some((project) => project.id === activeId)) return activeId;
  return visible[0]?.id ?? "";
}

/** Apply both lists from the lifecycle machine with the archive marker.
 * Only the project marker survives a restart. */
export function archiveProject(
  projects: Project[],
  id: string,
  at: string,
  suspending: readonly string[],
  parking: readonly string[] = [],
): Project[] {
  const project = findProject(projects, id);
  if (!project || project.archived) return projects;
  const panes = project.panes.map((pane): Pane => {
    if (parking.includes(pane.id)) return { ...pane, idle: { reason: "parked" } };
    return suspending.includes(pane.id) && pane.idle?.reason !== "suspended" ? suspendedAt(pane, at) : pane;
  });
  return projects.map((w) => (w.id === id ? { ...w, archived: { at, phase: "archiving" }, panes } : w));
}

/** The archive of `id` has done what it could: phase `"archived"`, owing
 * `warnings` (kept only when something is owed). Its panes were marked when
 * it began — nothing lands in a project while it is put away. Boot repair
 * settles again after each retry, with what is still owed. Same ref when the
 * project is not archived, or already settled exactly so. */
export function settleArchive(
  projects: Project[],
  id: string,
  warnings: ArchiveWarnings,
): Project[] {
  const project = findProject(projects, id);
  const archived = project?.archived;
  if (!project || !archived) return projects;
  const owed = warnings.reaps.length > 0 || warnings.disarm;
  const was = archived.warnings;
  const unchanged =
    archived.phase === "archived" &&
    (owed
      ? was !== undefined &&
        was.disarm === warnings.disarm &&
        was.reaps.length === warnings.reaps.length &&
        was.reaps.every((paneId, i) => paneId === warnings.reaps[i])
      : was === undefined);
  if (unchanged) return projects;
  const settled: ProjectArchived = {
    at: archived.at,
    phase: "archived",
    ...(owed && { warnings: { reaps: [...warnings.reaps], disarm: warnings.disarm } }),
  };
  return projects.map((w) => (w.id === id ? { ...w, archived: settled } : w));
}

/** Bring project `id` back: the marker goes and nothing else changes —
 * every pane stays as the archive left it, and waking them is the person's,
 * one by one. Same ref when it is not archived. */
export function restoreProject(projects: Project[], id: string): Project[] {
  if (!findProject(projects, id)?.archived) return projects;
  return projects.map((w) => {
    if (w.id !== id) return w;
    const { archived: _restored, ...rest } = w;
    return rest;
  });
}
