import type { WatchHandle } from "@keepdeck/plugin-api";
import type { FsScope } from "../plugins/capabilities";
import { log } from "../ipc/log";

interface Access {
  roots: string[];
  check?(): Promise<void>;
}

interface Backend {
  label: string;
  capture(path: string, scope: FsScope): Promise<Access>;
  subscribe(handler: (path: string) => void): Promise<() => void>;
  start(path: string, roots: string[], everywhere: boolean, join: boolean): Promise<void>;
  stop(path: string): Promise<void>;
}

interface Watch {
  subscribers: Set<(changed: boolean) => void>;
  registration?: Registration;
  armed: boolean;
}

interface Registration {
  scope: FsScope;
  roots?: string[];
  started: Promise<void>;
}

/** Share one OS watcher per path. Each handle owns its admission and disposal. */
export function makeWatchFanout(backend: Backend) {
  const watches = new Map<string, Watch>();
  const chains = new Map<string, Promise<void>>();
  let listener: Promise<() => void> | undefined;

  function warn() {
    log.warn("web:plugins", `${backend.label} watch failed`);
  }

  function broadcast(groups: Iterable<Watch>, changed: boolean) {
    for (const watch of groups) {
      for (const notify of [...watch.subscribers]) notify(changed);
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

  function register(watch: Watch, path: string, scope: FsScope, roots: string[]): Registration {
    const registration: Registration = {
      scope,
      started: enqueue(path, async () => {
        listener ??= backend.subscribe(changed).catch((error) => {
          listener = undefined;
          throw error;
        });
        await listener;
        registration.roots = roots;
        await backend.start(path, roots, scope === "everywhere", false);
        watch.armed = true;
      }),
    };
    watch.registration = registration;
    return registration;
  }

  function watchPath(path: string, scope: FsScope, onChange: () => void): WatchHandle {
    const watch: Watch = watches.get(path) ?? { subscribers: new Set(), armed: false };
    watches.set(path, watch);
    let access: Access;
    let pendingChange = false;
    let checking = true;
    let recheck = false;
    let rejoin = false;

    function dispose() {
      if (!watch.subscribers.delete(notify) || watch.subscribers.size) return;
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

    // A start or join can finish after withdrawal. Always send back this
    // subscriber's original grant, including for changes queued in flight.
    async function flush() {
      do {
        recheck = false;
        // The native join also checks that the registration still observes
        // the same directory on disk after a change of workspace facts.
        if (rejoin && access.check) {
          rejoin = false;
          await backend.start(path, access.roots, scope === "everywhere", true);
        }
        if (access.check) await access.check();
        if (!watch.subscribers.has(notify)) throw new Error("watch_disposed");
      } while (recheck);
      checking = false;
      if (pendingChange) deliver();
    }

    async function admit() {
      access = await backend.capture(path, scope);
      while (watch.subscribers.has(notify)) {
        const existing = watch.registration;
        const attempt = existing ?? register(watch, path, scope, access.roots);
        try {
          await attempt.started;
        } catch (error) {
          // A waiter with different authority may still establish the watch.
          if (!existing || !attempt.roots || !watch.subscribers.has(notify)) throw error;
          if (scope === attempt.scope && attempt.roots.length === access.roots.length &&
              attempt.roots.every((root) => access.roots.includes(root))) throw error;
          if (watch.registration === attempt) watch.registration = undefined;
          continue;
        }
        if (existing && watch.subscribers.has(notify)) {
          await backend.start(path, access.roots, scope === "everywhere", true);
        }
        return flush();
      }
      throw new Error("watch_disposed");
    }

    function refused() {
      if (!watch.subscribers.has(notify)) return;
      dispose();
      warn();
    }

    function notify(changed: boolean) {
      if (!watch.subscribers.has(notify)) return;
      pendingChange ||= changed;
      rejoin ||= !changed;
      if (checking) {
        recheck = true;
      } else if (access.check) {
        checking = true;
        void flush().catch(refused);
      } else if (pendingChange) {
        deliver();
      }
    }

    watch.subscribers.add(notify);
    const ready = admit();
    void ready.catch(refused);
    return { ready, dispose };
  }

  watchPath.rootsChanged = () => broadcast(watches.values(), false);
  return watchPath;
}
