import { errorMessage, type FileOpenHandler, type FileOpenRequest } from "@keepdeck/plugin-api";
import { paneExecutionCwd, remoteEndpointOf, projectDirectories, type Project } from "../domain/deck";
import type { PreviewTarget } from "../ipc/filePreview";
import type { StartProject } from "../ipc/generated/lifecycle/StartProject";
import type { DeckStore } from "./deckStore";
import type { Contribution } from "../plugins/registries/contributions";


/**
 * The file-open chain — what a host surface calls when the user asks to open
 * a file (today: ⌘-click on a terminal link). Registered plugin handlers are
 * tried in registration order; the system opener (the OS default app) is the
 * floor that always exists. There is deliberately NO stored preference
 * pointing into the chain: registry membership is the whole truth (a plugin
 * derives its registration from its own settings), so no toggle anywhere can
 * disagree with what a click actually does.
 */

export interface FileOpenOutcome {
  /** Who opened it: a handler's id, "superseded" for a retired click, or `"system"` for the OS default app. */
  via: string;
  /** Whether any registered handler passed on the request first — a caller
   * can say "opened externally" at the gesture instead of staying silent. */
  declined: boolean;
}

const folderPaths = ({ folders }: Pick<StartProject, "folders">) => Object.values(folders).map(({ cwd }) => cwd);

/** Capture the deck assignment at the gesture. Rust still chooses the live
 * owner independently. A path outside every project can go to the system,
 * a conflicting owner cannot. */
export function createFileAccess(
  deck: Pick<DeckStore, "getSnapshot" | "projectRoots" | "subscribe">,
  platform = globalThis.navigator?.platform ?? "",
) {
  // Files lists canonical names for these macOS directories. Match only a
  // complete first component and keep the original spelling for the pane grant.
  function pathName(path: string) {
    return platform.startsWith("Mac") && /^\/(?:tmp|var|etc)(?:\/|$)/.test(path)
      ? "/private" + path : path;
  }
  const directory = (cwd: string) => pathName(cwd).replace(/\/+$/, "");
  const contains = (dir: string, name: string) => name === dir || name.startsWith(dir + "/");

  // A nested root can appear and disappear between two reads of a scope.
  // Keep the latest claim per directory in arrival order. Scopes retain
  // only their position. Missing an evicted claim retires the scope.
  const claimLimit = 256;
  const claims = new Map<string, number>();
  let sequence = 0;
  let evicted = 0;
  let tracked = deck.projectRoots();
  function claim(dir: string) {
    if (!dir) return;
    claims.delete(dir);
    claims.set(dir, ++sequence);
    if (claims.size > claimLimit) {
      const oldest = claims.entries().next();
      if (!oldest.done) {
        const [name, position] = oldest.value;
        evicted = position;
        claims.delete(name);
      }
    }
  }
  function followRoots() {
    const roots = deck.projectRoots();
    if (roots === tracked) return;
    for (const [id, root] of roots) {
      const was = tracked.get(id);
      if (root === was) continue;
      const before = was ? folderPaths(was) : [];
      const homes = folderPaths(root).map(directory);
      for (const path of folderPaths(root)) {
        if (was?.instance !== root.instance || !before.includes(path)) claim(directory(path));
      }
      const homesBefore = before.map(directory);
      for (const [teamId, team] of Object.entries(root.teams)) {
        const dir = directory(team.cwd);
        if (!homes.includes(dir) && (was?.teams[teamId]?.cwd !== team.cwd || homesBefore.includes(dir))) claim(dir);
      }
    }
    tracked = roots;
  }

  // A pane stays in its directory when its team's target moves on. Only
  // directories no folder or team of that project is at are listed.
  type Start = { project: string; instance: string; assignedAt: number; dir: string; cwd: string };
  function paneStarts(projects: readonly Project[]) {
    const found = new Map<string, Start>();
    const roots = deck.projectRoots();
    for (const project of projects) {
      const root = roots.get(project.id);
      if (!root || root.instance !== project.instance) continue;
      const targets = new Set([...folderPaths(root), ...Object.values(root.teams).map(team => team.cwd)].map(directory));
      for (const pane of project.panes) {
        const cwd = remoteEndpointOf(pane) === null ? paneExecutionCwd(project, pane) : null;
        if (cwd === null) continue;
        const dir = directory(cwd);
        const key = JSON.stringify([project.id, project.instance, dir]);
        if (!dir || targets.has(dir) || found.has(key)) continue;
        found.set(key, { project: project.id, instance: project.instance, assignedAt: root.assignedAt, dir, cwd });
      }
    }
    return found;
  }

  let disposed = false;
  let listed: readonly Project[] | undefined;
  let starts: ReadonlyMap<string, Start> = new Map();
  let active = deck.getSnapshot().activeId;
  let epoch = 0;
  // A directory can outlive its last pane. Keep a token only for the
  // uninterrupted period in which the deck actually grants that directory.
  let shown: Project | undefined;
  let grants = new Map<string, object>();
  function follow() {
    const { projects, activeId } = deck.getSnapshot();
    const next = projects.find(project => project.id === activeId && !project.archived);
    const known = starts;
    if (listed !== projects) {
      listed = projects;
      starts = paneStarts(projects);
    }
    if (active !== activeId || shown?.instance !== next?.instance) {
      active = activeId;
      epoch++;
      claims.clear();
      evicted = sequence;
      tracked = deck.projectRoots();
    } else {
      followRoots();
      for (const [key, { dir }] of starts) if (!known.has(key)) claim(dir);
    }
    if (shown === next) return;
    shown = next;
    const visible = new Map<string, object>();
    if (shown) {
      for (const dir of projectDirectories(shown)) visible.set(dir, grants.get(dir) ?? {});
    }
    grants = visible;
  }
  follow();
  const stop = deck.subscribe(follow);

  type Owner = { target: PreviewTarget; grant: object; dir: string };
  function owner(
    path: string,
    roots: ReturnType<DeckStore["projectRoots"]>,
    held: ReadonlyMap<string, Start>,
    projectAtClick: Project | undefined,
    visible: ReadonlyMap<string, object>,
  ): Owner | null | undefined {
    const name = pathName(path);
    let depth = 0;
    let selected: Owner | null | undefined = null;
    for (const [project, root] of roots) {
      const homes = folderPaths(root).map(directory);
      const consider = (team: string | null, cwd: string, assignedAt: number) => {
        const dir = directory(cwd);
        if (!dir || (team !== null && homes.includes(dir)) || dir.length < depth) return;
        if (!contains(dir, name)) return;
        const grant = visible.get(cwd);
        selected = dir.length > depth && projectAtClick?.id === project
          && projectAtClick.instance === root.instance && grant
          ? { target: { project, instance: root.instance, team, assignedAt }, grant, dir } : undefined;
        depth = dir.length;
      };
      for (const folder of Object.values(root.folders)) consider(null, folder.cwd, folder.assignedAt);
      for (const [team, directory] of Object.entries(root.teams)) {
        consider(team, directory.cwd, directory.assignedAt);
      }
    }
    // A pane's own directory only adds a deeper root. At an equal path the
    // folder or team above decides. Two projects' panes conflict.
    let started = false;
    for (const { project, instance, assignedAt, dir, cwd } of held.values()) {
      if (dir.length < depth || (dir.length === depth && !started) || !contains(dir, name)) continue;
      const grant = visible.get(cwd);
      selected = dir.length > depth && projectAtClick?.id === project
        && projectAtClick.instance === instance && grant
        ? { target: { project, instance, team: null, assignedAt, start: cwd }, grant, dir } : undefined;
      depth = dir.length;
      started = true;
    }
    return selected;
  }

  function begin() {
    const turn = epoch;
    const start = sequence;
    const roots = deck.projectRoots();
    const held = starts;
    const project = shown;
    const visible = grants;
    return (path: string) => {
      const original = owner(path, roots, held, project, visible);
      const target = original?.target;
      const name = pathName(path);
      let seen = start;
      return {
        target,
        subscribe: deck.subscribe,
        current() {
          if (disposed || turn !== epoch || original === undefined || seen < evicted) return false;
          if (seen !== sequence) {
            for (const [dir, position] of claims) {
              if (position > seen && dir.length >= (original?.dir.length ?? 0) && contains(dir, name)) {
                return false;
              }
            }
            seen = sequence;
          }
          const now = owner(path, deck.projectRoots(), starts, shown, grants);
          if (!original || !now) return original === now;
          return original.grant === now.grant && now.target.project === original.target.project
            && now.target.instance === original.target.instance && now.target.team === original.target.team
            && now.target.start === original.target.start
            && now.target.assignedAt === original.target.assignedAt;
        },
      };
    };
  }

  return {
    begin,
    capture: (path: string) => begin()(path),
    dispose() {
      disposed = true;
      stop();
    },
  };
}

export type CaptureFile = ReturnType<typeof createFileAccess>["capture"];

/** Factory over the live handler list + the system floor. The app composition
 * root binds one instance to its own plugin registries. */
export function createFileOpenManager(
  handlers: () => readonly Contribution<FileOpenHandler>[],
  systemOpen: (path: string) => Promise<void>,
  warn: (message: string) => void,
  files?: Pick<ReturnType<typeof createFileAccess>, "begin">,
  resolve?: (path: string) => Promise<string>,
) {
  let latest = 0;
  return {
    /** A tree gesture bypasses this chain but replaces its pending request. */
    supersede() { latest++; },
    async open(request: FileOpenRequest): Promise<FileOpenOutcome> {
      const turn = ++latest;
      const bind = files?.begin();
      if (resolve && (!request.path.startsWith("/") || /\/(?:\.{1,2})?(?:\/|$)/.test(request.path))) {
        try {
          request = { ...request, path: await resolve(request.path) };
        } catch (error) {
          if (turn !== latest) return { via: "superseded", declined: false };
          throw error;
        }
      }
      const source = bind?.(request.path);
      if (turn !== latest || (source && !source.current())) {
        return { via: "superseded", declined: false };
      }
      let declined = false;
      for (const handler of handlers()) {
        const { pluginId, entry } = handler;
        if (!handlers().includes(handler)) return { via: "superseded", declined };
        try {
          if (await entry.open(request)) return { via: entry.id, declined };
        } catch (error) {
          // A failing handler must not eat the click — logged, then treated
          // as a decline so the chain still lands the file somewhere.
          warn(
            `file-open handler ${pluginId}:${entry.id} failed for ${request.path}: ${errorMessage(error)}`,
          );
        }
        if (turn !== latest || !handlers().includes(handler) || (source && !source.current())) {
          return { via: "superseded", declined };
        }
        declined = true;
      }
      await systemOpen(request.path);
      return { via: "system", declined };
    },
  };
}

export type FileOpenManager = ReturnType<typeof createFileOpenManager>;
