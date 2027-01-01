import { errorMessage, type ViewFacts, type VisibleView, type WatchHandle } from "@keepdeck/plugin-api";
import { followRootSelection, initialRootSelection, pickRoot, projectRoots } from "@keepdeck/ui-kit/rootSelection";
import type { ListPlace } from "@keepdeck/ui-kit/useListPlace";
import type { FilesPorts } from "./runtime";
import {
  initTree, refreshTargets, setChildren, setError, setLoading, toggleExpanded, type TreeState,
} from "./domain/tree";

interface Watch {
  handle?: WatchHandle;
  timer?: ReturnType<typeof setTimeout>;
}

interface Snapshot {
  targets: ReturnType<typeof projectRoots>["targets"];
  /** The place picked among them. */
  target: string | undefined;
  state: TreeState;
  cursor: string | null;
  goTo: ListPlace | null;
  interactive: boolean;
}

/** The tree of a tab with no root: it has no path, and nothing reads it. */
const NO_ROOT = "";

/** One registration in one workspace. Navigation outlives the listing, reads
 * and watches. Every result must still own its path at publication time. */
export function createFileTree(initial: VisibleView, { services: { fs }, log }: FilesPorts) {
  const listeners = new Set<() => void>();
  const expanded = new Map<string, string[]>();
  const watches = new Map<string, Watch>();
  const reads = new Map<string, object>();
  let snapshot: Snapshot | null = null;
  let disposed = false;
  const first = projectRoots(initial);
  let selection = initialRootSelection(first.input);
  let targets = first.targets;
  let interactive = initial.interactive;
  /** The directory of the picked place. */
  let root = rootOf();
  let started: string | undefined;
  let state = initTree(root ?? NO_ROOT);
  let cursor: string[] = [];
  let anchor: string[] = [];
  let place: ListPlace | null = null;
  let restoring = false;
  let goTo: ListPlace | null = null;

  function rootOf() {
    return targets.find(({ value }) => value === selection.target)?.cwd;
  }

  function publish() {
    if (restoring && !reads.size) {
      // Only a successful listing can prove that the anchor disappeared.
      // Keep the old place through an error so a retry can restore it.
      if (place && (state.nodes[place.key] || !anchor.length)) {
        goTo = { ...place };
        restoring = false;
      }
    }
    snapshot = { state, targets, target: selection.target, cursor: cursor[0] ?? null, goTo, interactive };
    for (const listener of listeners) listener();
  }

  function unwatch(path: string) {
    const current = watches.get(path);
    watches.delete(path);
    clearTimeout(current?.timer);
    try {
      current?.handle?.dispose();
    } catch {
      log.warn("Directory watch cleanup failed");
    }
  }

  function stop() {
    snapshot = null;
    reads.clear();
    for (const path of watches.keys()) unwatch(path);
    state = initTree(root ?? NO_ROOT);
    goTo = null;
  }

  function watch(path: string) {
    if (watches.has(path)) return;
    const current: Watch = {};
    watches.set(path, current);
    const refused = () => {
      if (watches.get(path) !== current) return;
      unwatch(path);
      log.warn("Directory watch refused");
    };
    try {
      current.handle = fs.watch(path, () => {
        if (watches.get(path) !== current) return;
        clearTimeout(current.timer);
        current.timer = setTimeout(() => {
          if (watches.get(path) === current) void load(path);
        }, 250);
      });
      void current.handle.ready.catch(refused);
    } catch {
      refused();
    }
  }

  // Keep the ancestry of navigation keys only. A /tmp root can supply
  // /private/tmp children, so spelling alone cannot identify the parent.
  function trail(key: string | null) {
    const paths: string[] = [];
    let path = key;
    while (path && state.nodes[path] && path !== root) {
      paths.push(path);
      path = state.nodes[path].parent ?? null;
    }
    return paths;
  }

  // Check only the branch just listed. Siblings may still be loading.
  function reconcile(path: string) {
    const lost = (saved: string[]) => {
      const index = path === root ? saved.length : saved.indexOf(path);
      if (index <= 0) return false;
      const child = state.nodes[saved[index - 1]];
      return !child || (index > 1 && child.kind !== "dir");
    };
    if (lost(cursor)) cursor = trail(path);
    if (lost(anchor)) anchor = [];
    for (const [saved, parents] of expanded) {
      if (lost(parents) || (state.nodes[saved] && state.nodes[saved].kind !== "dir")) expanded.delete(saved);
    }
    for (const saved of [...watches.keys(), ...reads.keys()]) {
      if (state.nodes[saved]?.kind !== "dir") {
        reads.delete(saved);
        unwatch(saved);
      }
    }
    for (const child of state.nodes[path].children) {
      if (!expanded.has(child)) continue;
      if (!state.nodes[child].expanded) state = toggleExpanded(state, child);
      if (!state.nodes[child].loaded && !reads.has(child)) void load(child);
    }
  }

  async function load(path: string) {
    if (disposed || state.nodes[path]?.kind !== "dir") return;
    const token = {};
    reads.set(path, token);
    state = setLoading(state, path);
    publish();
    if (reads.get(path) !== token) return;
    try {
      const entries = await fs.readDir(path);
      if (reads.get(path) !== token) return;
      state = setChildren(state, path, entries);
      watch(path);
      if (reads.get(path) === token) reconcile(path);
    } catch (cause) {
      if (reads.get(path) !== token) return;
      const message = errorMessage(cause);
      log.warn(`readDir failed for ${path}: ${message}`);
      state = setError(state, path, message);
    }
    if (reads.get(path) !== token) return;
    reads.delete(path);
    publish();
  }

  function start() {
    root = rootOf();
    const moved = state.rootPath !== (root ?? NO_ROOT);
    // The same path attached again: what was read and watched is over.
    if (moved || started !== selection.target) stop();
    started = selection.target;
    if (moved) {
      cursor = [];
      anchor = [];
      place = null;
      expanded.clear();
    }
    restoring = !!place;
    if (root === undefined) publish();
    else void load(root);
  }

  start();
  return {
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    getSnapshot: () => snapshot,
    update(facts: ViewFacts) {
      if (disposed) return;
      if (facts.place === "hidden") {
        if (!snapshot) return;
        stop();
        for (const listener of listeners) listener();
        return;
      }
      const next = projectRoots(facts);
      selection = followRootSelection(selection, next.input);
      targets = next.targets;
      interactive = facts.interactive;
      if (!snapshot || selection.target !== started) start();
      else publish();
    },
    dispose() {
      disposed = true;
      stop();
      listeners.clear();
    },
    pick(target: string) {
      if (!snapshot || !targets.some((option) => option.value === target)) return;
      // A click on the folder already shown makes it the person's choice.
      selection = pickRoot(selection, target);
      if (target !== started) start();
    },
    select(path: string | null) {
      if (!snapshot || cursor[0] === path) return;
      cursor = trail(path);
      restoring = false;
      publish();
    },
    currentPlace: () => restoring ? null : place,
    onPlace(next: ListPlace) {
      if (!snapshot || restoring) return;
      if (place?.key !== next.key) anchor = trail(next.key);
      place = next;
    },
    toggle(path: string) {
      const node = state.nodes[path];
      if (!snapshot || node?.kind !== "dir") return;
      state = toggleExpanded(state, path);
      if (node.expanded) expanded.delete(path);
      else expanded.set(path, trail(path));
      if (!node.expanded && !node.loading && (!node.loaded || !watches.has(path))) void load(path);
      else publish();
    },
    refresh() {
      if (!snapshot || selection.target === undefined) return;
      for (const path of refreshTargets(state)) void load(path);
    },
  };
}

export type FileTree = ReturnType<typeof createFileTree>;
