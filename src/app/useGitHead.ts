import { useCallback, useEffect, useState } from "react";
import { gitWatchPaths, type GitPosition } from "../domain/deck";
import { onWorktreeHead, unwatchWorktree, watchWorktree } from "../ipc/worktree";
import type { WorktreeHead } from "../ipc/worktree";
import type { Deck } from "./useDeck";

function positionFromEvent(head: WorktreeHead): GitPosition | null {
  if (head.branch) return { branch: head.branch };
  if (head.head) return { head: head.head };
  return null;
}

function samePosition(a: GitPosition | undefined, b: GitPosition | null): boolean {
  return (a?.branch ?? null) === (b?.branch ?? null) && (a?.head ?? null) === (b?.head ?? null);
}

// Keep the path claimed even while registration is refused. Otherwise every
// pane title change can launch another git process for a non-repository.
interface Watch {
  registered: boolean;
  retry?: ReturnType<typeof setTimeout>;
}

// One app controller per webview. Native watchers are keyed only by path, so
// even a reply to the previous mount must see a new owner's claim.
const watches = new Map<string, Watch>();

function stopWatch(path: string, watch: Watch) {
  watches.delete(path);
  clearTimeout(watch.retry);
  if (watch.registered) void unwatchWorktree(path).catch(() => {});
}

function startWatch(path: string, clearHead: () => void) {
  const watch: Watch = { registered: false };
  watches.set(path, watch);

  async function register(delayMs: number) {
    watch.retry = undefined;
    try {
      await watchWorktree(path);
    } catch {
      if (watches.get(path) !== watch) return;
      clearHead();
      // Spread retries after a bulk restore. A folder may become a repository
      // much later, so keep trying at most once per two minutes after backoff.
      watch.retry = setTimeout(() => {
        void register(Math.min(delayMs * 2, 120_000));
      }, delayMs * (1 + Math.random()));
      return;
    }
    // Rust installs the watcher before replying. A close while awaiting it
    // still owes an unwatch, unless another pane now owns the same path.
    const current = watches.get(path);
    if (current && current.retry === undefined) current.registered = true;
    else void unwatchWorktree(path).catch(() => {});
  }
  void register(5_000);
}

/**
 * Runtime git HEAD observations, keyed by the pane execution path that
 * `gitWatchPaths` derives from deck domain state. The deck remains durable model state;
 * current branch/detached HEAD is an app-runtime observation used by UI badges
 * and close-time worktree cleanup.
 */
export function useGitHead(deck: Deck): ReadonlyMap<string, GitPosition> {
  const [heads, setHeads] = useState<ReadonlyMap<string, GitPosition>>(
    () => new Map(),
  );
  const [ready, setReady] = useState(false);

  const record = useCallback((path: string, next: GitPosition | null) => {
    setHeads((prev) => {
      if (samePosition(prev.get(path), next)) return prev;
      const copy = new Map(prev);
      if (next) copy.set(path, next);
      else copy.delete(path);
      return copy;
    });
  }, []);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | null = null;
    void onWorktreeHead((head) => {
      // The first HEAD can arrive before registration resolves.
      const watch = watches.get(head.path);
      if (disposed || !watch || watch.retry !== undefined) return;
      record(head.path, positionFromEvent(head));
    }).then((u) => {
      if (disposed) {
        u();
      } else {
        unlisten = u;
        setReady(true);
      }
    });
    return () => {
      disposed = true;
      unlisten?.();
      for (const [path, watch] of watches) stopWatch(path, watch);
    };
  }, [record]);

  useEffect(() => {
    if (!ready) return;
    const current = gitWatchPaths(deck.workspaces);
    for (const path of current) {
      if (!watches.has(path)) startWatch(path, () => record(path, null));
    }
    // All current paths are accounted for. Only a larger map can have removals.
    if (watches.size === current.size) return;
    for (const [path, watch] of watches) {
      if (current.has(path)) continue;
      stopWatch(path, watch);
      record(path, null);
    }
  }, [ready, deck.workspaces, record]);

  return heads;
}
