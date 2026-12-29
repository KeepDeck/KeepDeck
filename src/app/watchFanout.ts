import type { WatchHandle } from "@keepdeck/plugin-api";
import type { FsScope } from "../plugins/capabilities";
import { log } from "../ipc/log";

interface Backend {
  label: string;
  subscribe(handler: (path: string) => void): Promise<() => void>;
  start(path: string, roots: string[], everywhere: boolean, join: boolean): Promise<void>;
  stop(path: string): Promise<void>;
}

type Roots = Set<string>;
interface Subscriber {
  scope: FsScope;
  notify(roots: Roots, changed: boolean): void;
}

interface Watch {
  subscribers: Set<Subscriber>;
  registration?: Registration;
  armed: boolean;
}

interface Registration {
  scope: FsScope;
  roots?: Roots;
  started: Promise<void>;
}

function sameRoots(a: Roots, b: Roots): boolean {
  if (a.size !== b.size) return false;
  for (const root of a) if (!b.has(root)) return false;
  return true;
}

/** Share one OS watcher per path. Each handle owns its admission and disposal. */
export function makeWatchFanout(
  backend: Backend,
  rootsForScope: (scope: FsScope) => string[] = () => [],
) {
  const watches = new Map<string, Watch>();
  const chains = new Map<string, Promise<void>>();
  const snapshots = new Map<FsScope, Roots>();
  let listener: Promise<() => void> | undefined;

  function warn() {
    log.warn("web:plugins", `${backend.label} watch failed`);
  }

  // Keep the same snapshot when a deck update only reorders directories.
  function snapshot(scope: FsScope): Roots {
    const current = new Set(rootsForScope(scope));
    const last = snapshots.get(scope);
    if (last && sameRoots(current, last)) return last;
    snapshots.set(scope, current);
    return current;
  }

  function broadcast(groups: Iterable<Watch>, changed: boolean) {
    const roots = new Map<FsScope, Roots>();
    for (const watch of groups) {
      for (const sub of [...watch.subscribers]) {
        const current = roots.get(sub.scope) ?? snapshot(sub.scope);
        roots.set(sub.scope, current);
        sub.notify(current, changed);
      }
    }
  }

  // Only registration and removal mutate the backend. A slow admission check
  // must not delay another subscriber or hold up disposal of the last one.
  function enqueue(path: string, operation: () => Promise<void>): Promise<void> {
    const result = (chains.get(path) ?? Promise.resolve()).then(operation);
    const tail = result.catch(warn).finally(() => {
      if (chains.get(path) === tail) chains.delete(path);
    });
    chains.set(path, tail);
    return result;
  }

  function changed(path: string) {
    const watch = watches.get(path);
    // A previous registration may still be stopping ahead of this start.
    if (!watch?.registration?.roots) return;
    broadcast([watch], true);
  }

  function register(watch: Watch, path: string, scope: FsScope): Registration {
    const registration: Registration = {
      scope,
      started: enqueue(path, async () => {
        // One listener for the lifetime of the service. A failed listen must
        // reject ready and let the next watch attempt subscribe again.
        listener ??= backend.subscribe(changed).catch((error) => {
          listener = undefined;
          throw error;
        });
        await listener;
        registration.roots = snapshot(scope);
        await backend.start(path, [...registration.roots], scope === "everywhere", false);
        watch.armed = true;
      }),
    };
    watch.registration = registration;
    return registration;
  }

  function watchPath(path: string, scope: FsScope, onChange: () => void): WatchHandle {
    const watch: Watch = watches.get(path) ?? { subscribers: new Set(), armed: false };
    watches.set(path, watch);
    const sub = { scope, notify };
    let approved: Roots | undefined;
    let pendingChange = false;

    function dispose() {
      if (!watch.subscribers.delete(sub) || watch.subscribers.size) return;
      watches.delete(path);
      void enqueue(path, async () => {
        if (watch.armed) await backend.stop(path);
      });
    }

    function deliver() {
      pendingChange = false;
      try {
        onChange();
      } catch {
        log.warn("web:plugins", `${backend.label} watch subscriber threw`);
      }
    }

    // Undefined approval also marks an outstanding check. Changes carry no
    // payload, so a single refresh after admission covers a burst of them.
    async function admit(roots?: Roots) {
      let verified: Roots | undefined;
      while (!roots && watch.subscribers.has(sub)) {
        const existing = watch.registration;
        const attempt = existing ?? register(watch, path, scope);
        try {
          await attempt.started;
          if (!existing) verified = attempt.roots;
          break;
        } catch (error) {
          // A refusal applies to waiters with the same authority. A different
          // scope can still establish the first registration for this path.
          if (
            !existing || !attempt.roots || !watch.subscribers.has(sub) ||
            (scope === attempt.scope && sameRoots(attempt.roots, snapshot(scope)))
          ) {
            throw error;
          }
          if (watch.registration === attempt) watch.registration = undefined;
        }
      }
      while (watch.subscribers.has(sub)) {
        const current = roots ?? snapshot(scope);
        if (verified === current) {
          approved = verified;
          if (pendingChange) deliver();
          return;
        }
        await backend.start(path, [...current], scope === "everywhere", true);
        verified = current;
        roots = undefined;
      }
      throw new Error("watch_disposed");
    }

    function refused() {
      if (!watch.subscribers.has(sub)) return;
      dispose();
      warn();
    }

    function notify(roots: Roots, changed: boolean) {
      if (!watch.subscribers.has(sub)) return;
      pendingChange ||= changed;
      if (!approved) return;
      if (approved !== roots) {
        approved = undefined;
        void admit(roots).catch(refused);
      } else if (pendingChange) {
        deliver();
      }
    }

    watch.subscribers.add(sub);
    const ready = admit();
    void ready.catch(refused);
    return { ready, dispose };
  }

  watchPath.rootsChanged = () => broadcast(watches.values(), false);
  return watchPath;
}
