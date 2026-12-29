import { errorMessage, type FileOpenHandler, type FileOpenRequest } from "@keepdeck/plugin-api";
import { workspaceDirectories } from "../domain/deck";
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
export function createFileAccess(deck: Pick<DeckStore, "getSnapshot" | "workspaceRoots" | "subscribe">) {
  let disposed = false;
  let active = deck.getSnapshot().activeId;
  let epoch = 0;
  const stop = deck.subscribe(() => {
    const id = deck.getSnapshot().activeId;
    if (active !== id) {
      active = id;
      epoch++;
    }
  });

  function owner(path: string): PreviewTarget | null | undefined {
    const { workspaces, activeId } = deck.getSnapshot();
    const shown = workspaces.find(ws => ws.id === activeId && !ws.archived);
    let depth = 0;
    let selected: PreviewTarget | null | undefined = null;
    for (const [workspace, root] of deck.workspaceRoots()) {
      const home = root.cwd.replace(/\/+$/, "");
      const consider = (team: string | null, cwd: string, assignedAt: number) => {
        const dir = cwd.replace(/\/+$/, "");
        if (!dir || (team !== null && dir === home) || dir.length < depth) return;
        if (path !== dir && !path.startsWith(dir + "/")) return;
        selected = dir.length > depth && shown?.id === workspace && shown.instance === root.instance
          && workspaceDirectories(shown).has(cwd)
          ? { workspace, instance: root.instance, team, assignedAt } : undefined;
        depth = dir.length;
      };
      consider(null, root.cwd, root.assignedAt);
      for (const [team, directory] of Object.entries(root.teams)) {
        consider(team, directory.cwd, directory.assignedAt);
      }
    }
    return selected;
  }

  return {
    capture(path: string) {
      const turn = epoch;
      const target = owner(path);
      return {
        target,
        subscribe: deck.subscribe,
        current() {
          if (disposed || turn !== epoch || target === undefined) return false;
          const now = owner(path);
          return target === null ? now === null :
            now?.workspace === target.workspace && now.instance === target.instance
            && now.team === target.team && now.assignedAt === target.assignedAt;
        },
      };
    },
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
  capture?: CaptureFile,
) {
  let latest = 0;
  return {
    async open(request: FileOpenRequest): Promise<FileOpenOutcome> {
      const turn = ++latest;
      const source = capture?.(request.path);
      if (source && !source.current()) return { via: "superseded", declined: false };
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
