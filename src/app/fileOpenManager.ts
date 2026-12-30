import { errorMessage, type FileOpenHandler, type FileOpenRequest } from "@keepdeck/plugin-api";
import { workspaceDirectories, type Workspace } from "../domain/deck";
import type { PreviewTarget } from "../ipc/filePreview";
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

/** Capture the deck assignment at the gesture. Rust still chooses the live
 * owner independently. A path outside every workspace can go to the system,
 * a conflicting owner cannot. */
export function createFileAccess(
  deck: Pick<DeckStore, "getSnapshot" | "workspaceRoots" | "subscribe">,
  platform = globalThis.navigator?.platform ?? "",
) {
  // Files lists canonical names for these macOS directories. Match only a
  // complete first component and keep the original spelling for the pane grant.
  function pathName(path: string) {
    return platform.startsWith("Mac") && /^\/(?:tmp|var|etc)(?:\/|$)/.test(path)
      ? "/private" + path : path;
  }
  let disposed = false;
  let active = deck.getSnapshot().activeId;
  let epoch = 0;
  // A directory can outlive its last pane. Keep a token only for the
  // uninterrupted period in which the deck actually grants that directory.
  let shown: Workspace | undefined;
  let grants = new Map<string, object>();
  function follow() {
    const { workspaces, activeId } = deck.getSnapshot();
    const next = workspaces.find(ws => ws.id === activeId && !ws.archived);
    if (active !== activeId || shown?.instance !== next?.instance) {
      active = activeId;
      epoch++;
    }
    if (shown === next) return;
    shown = next;
    const visible = new Map<string, object>();
    if (shown) {
      for (const dir of workspaceDirectories(shown)) visible.set(dir, grants.get(dir) ?? {});
    }
    grants = visible;
  }
  follow();
  const stop = deck.subscribe(follow);

  type Owner = { target: PreviewTarget; grant: object };
  function owner(
    path: string,
    roots: ReturnType<DeckStore["workspaceRoots"]>,
    workspaceAtClick: Workspace | undefined,
    visible: ReadonlyMap<string, object>,
  ): Owner | null | undefined {
    const name = pathName(path);
    let depth = 0;
    let selected: Owner | null | undefined = null;
    for (const [workspace, root] of roots) {
      const home = pathName(root.cwd).replace(/\/+$/, "");
      const consider = (team: string | null, cwd: string, assignedAt: number) => {
        const dir = pathName(cwd).replace(/\/+$/, "");
        if (!dir || (team !== null && dir === home) || dir.length < depth) return;
        if (name !== dir && !name.startsWith(dir + "/")) return;
        const grant = visible.get(cwd);
        selected = dir.length > depth && workspaceAtClick?.id === workspace
          && workspaceAtClick.instance === root.instance && grant
          ? { target: { workspace, instance: root.instance, team, assignedAt }, grant } : undefined;
        depth = dir.length;
      };
      consider(null, root.cwd, root.assignedAt);
      for (const [team, directory] of Object.entries(root.teams)) {
        consider(team, directory.cwd, directory.assignedAt);
      }
    }
    return selected;
  }

  function begin() {
    const turn = epoch;
    const roots = deck.workspaceRoots();
    const workspace = shown;
    const visible = grants;
    return (path: string) => {
      const original = owner(path, roots, workspace, visible);
      const target = original?.target;
      return {
        target,
        subscribe: deck.subscribe,
        current() {
          if (disposed || turn !== epoch || original === undefined) return false;
          const now = owner(path, deck.workspaceRoots(), shown, grants);
          if (!original || !now) return original === now;
          return original.grant === now.grant && now.target.workspace === original.target.workspace
            && now.target.instance === original.target.instance && now.target.team === original.target.team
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
        request = { ...request, path: await resolve(request.path) };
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
