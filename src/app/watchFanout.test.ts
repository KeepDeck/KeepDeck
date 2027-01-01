import { describe, expect, it, vi } from "vitest";
import { log } from "../ipc/log";
import { makeWatchFanout } from "./watchFanout";

function signal() {
  let resolve!: () => void;
  let reject!: (error: Error) => void;
  const promise = new Promise<void>((done, fail) => {
    resolve = done;
    reject = fail;
  });
  return { promise, resolve, reject };
}

function fakeBackend() {
  let emit: ((path: string) => void) | undefined;
  const landed: string[] = [];
  const stopped = signal();
  const backend = {
    label: "fs",
    capture: async () => ({ roots: [] }),
    subscribe: vi.fn(async (handler: (path: string) => void) => {
      emit = handler;
      return () => {};
    }),
    start: vi.fn(async (path: string, _roots: string[], _everywhere: boolean, join: boolean) => {
      if (!join) landed.push(`start:${path}`);
    }),
    stop: vi.fn(async (path: string) => {
      landed.push(`stop:${path}`);
      stopped.resolve();
    }),
  };
  function holdNext() {
    const entered = signal();
    const gate = signal();
    backend.start.mockImplementationOnce(async (path, _roots, _everywhere, join) => {
      entered.resolve();
      await gate.promise;
      if (!join) landed.push(`start:${path}`);
    });
    return { entered: entered.promise, allow: gate.resolve, deny: gate.reject };
  }
  return { backend, landed, stopped: stopped.promise, holdNext, fire: (path: string) => emit?.(path) };
}

describe("watch fanout", () => {
  it("drops a delayed admission and its queued change when the same path has a new grant", async () => {
    const { backend, fire, holdNext, stopped } = fakeBackend();
    let generation = 1;
    const capture = async () => {
      const original = generation;
      return {
        roots: ["/repo"],
        async check() {
          if (original !== generation) throw new Error("revoked");
        },
      };
    };
    const service = { ...backend, capture };
    const watch = makeWatchFanout(service);
    const start = holdNext();
    const stale = vi.fn();
    const handle = watch("/repo", "workspace", stale);
    await start.entered;
    fire("/repo");
    // No intermediate deck notification reaches this watcher.
    generation++;
    start.allow();
    await expect(handle.ready).rejects.toThrow("revoked");
    await stopped;
    expect(stale).not.toHaveBeenCalled();

    const delivered = signal();
    await watch("/repo", "workspace", delivered.resolve).ready;
    fire("/repo");
    await delivered.promise;
    expect(stale).not.toHaveBeenCalled();
  });

  it("checks each handle even for the same callback and releases only the last one", async () => {
    const { backend, fire, stopped, landed } = fakeBackend();
    const watch = makeWatchFanout(backend);
    const cb = vi.fn();
    const first = watch("/repo", "workspace", cb);
    const second = watch("/repo", "workspace", cb);
    await Promise.all([first.ready, second.ready]);
    expect(backend.start.mock.calls).toEqual([
      ["/repo", [], false, false],
      ["/repo", [], false, true],
    ]);

    fire("/repo");
    expect(cb).toHaveBeenCalledTimes(2);
    first.dispose();
    first.dispose();
    fire("/repo");
    expect(cb).toHaveBeenCalledTimes(3);
    second.dispose();
    second.dispose();
    await stopped;
    expect(landed).toEqual(["start:/repo", "stop:/repo"]);
  });

  it("isolates throwing subscribers and skips a handle disposed during dispatch", async () => {
    const { backend, fire } = fakeBackend();
    const watch = makeWatchFanout(backend);
    const gone = vi.fn();
    const stays = vi.fn();
    const first = watch("/repo", "workspace", () => {
      second.dispose();
      throw new Error("subscriber blew up");
    });
    const second = watch("/repo", "workspace", gone);
    const third = watch("/repo", "workspace", stays);
    const other = watch("/other", "workspace", stays);
    await Promise.all([first.ready, second.ready, third.ready, other.ready]);

    fire("/repo");
    fire("/other");
    expect(gone).not.toHaveBeenCalled();
    expect(stays).toHaveBeenCalledTimes(2);
    expect(backend.subscribe).toHaveBeenCalledOnce();
  });

  it("orders a pending start, stop and re-watch without forwarding old events", async () => {
    const { backend, landed, holdNext, fire } = fakeBackend();
    const watch = makeWatchFanout(backend);
    const first = holdNext();
    const handle = watch("/repo", "workspace", vi.fn());
    await first.entered;
    handle.dispose();
    const change = vi.fn();
    const next = watch("/repo", "workspace", change);
    fire("/repo");
    first.allow();
    await next.ready;
    expect(landed).toEqual(["start:/repo", "stop:/repo", "start:/repo"]);
    expect(change).not.toHaveBeenCalled();
    fire("/repo");
    expect(change).toHaveBeenCalledOnce();
  });

  it("rejects a failed listener before starting and retries the subscription", async () => {
    const { backend, fire } = fakeBackend();
    backend.subscribe.mockRejectedValueOnce(new Error("listen failed"));
    const watch = makeWatchFanout(backend);
    await expect(watch("/repo", "workspace", vi.fn()).ready).rejects.toThrow("listen failed");
    expect(backend.start).not.toHaveBeenCalled();
    const change = vi.fn();
    await watch("/repo", "workspace", change).ready;
    fire("/repo");
    expect(change).toHaveBeenCalledOnce();
    expect(backend.stop).not.toHaveBeenCalled();
  });

  it("shares a registration refusal only with equal waiters and permits a fresh retry", async () => {
    const { backend, fire } = fakeBackend();
    backend.start.mockRejectedValueOnce(new Error("no watchers left"));
    const watch = makeWatchFanout(backend);
    const cb = vi.fn();
    const first = watch("/repo", "workspace", cb);
    const second = watch("/repo", "workspace", cb);
    await expect(first.ready).rejects.toThrow("no watchers left");
    await expect(second.ready).rejects.toThrow("no watchers left");
    expect(backend.start).toHaveBeenCalledOnce();

    await watch("/repo", "workspace", cb).ready;
    first.dispose();
    second.dispose();
    fire("/repo");
    expect(cb).toHaveBeenCalledOnce();
    expect(backend.start).toHaveBeenLastCalledWith("/repo", [], false, false);
    expect(backend.stop).not.toHaveBeenCalled();
  });

  it("lets a different scope establish the watcher after a denied first start", async () => {
    const { backend, fire, holdNext } = fakeBackend();
    const watch = makeWatchFanout({
      ...backend,
      capture: async (_, scope) => ({ roots: scope === "workspace" ? ["/other"] : [] }),
    });
    const start = holdNext();
    const refused = vi.fn();
    const allowed = vi.fn();
    const first = watch("/repo", "workspace", refused);
    const second = watch("/repo", "everywhere", allowed);
    const third = watch("/repo", "everywhere", allowed);
    await start.entered;
    start.deny(new Error("outside"));
    await expect(first.ready).rejects.toThrow("outside");
    await Promise.all([second.ready, third.ready]);
    expect(backend.start.mock.calls).toEqual([
      ["/repo", ["/other"], false, false],
      ["/repo", [], true, false],
      ["/repo", [], true, true],
    ]);
    fire("/repo");
    expect(refused).not.toHaveBeenCalled();
    expect(allowed).toHaveBeenCalledTimes(2);
    expect(backend.stop).not.toHaveBeenCalled();
  });

  it("withholds events during start and join and coalesces changes once admitted", async () => {
    const { backend, fire, holdNext } = fakeBackend();
    const watch = makeWatchFanout(backend);
    const start = holdNext();
    const join = holdNext();
    const a = vi.fn();
    const b = vi.fn();
    const first = watch("/repo", "everywhere", a);
    const second = watch("/repo", "workspace", b);
    await start.entered;
    fire("/repo");
    expect(backend.start).toHaveBeenCalledOnce();
    expect(a).not.toHaveBeenCalled();
    start.allow();
    await first.ready;
    await join.entered;
    expect(a).toHaveBeenCalledOnce();
    fire("/repo");
    expect(a).toHaveBeenCalledTimes(2);
    expect(b).not.toHaveBeenCalled();
    join.allow();
    await second.ready;
    expect(b).toHaveBeenCalledOnce();
  });

  it("refuses a narrow join without exposing the path or retiring a wider watch", async () => {
    const { backend, fire, holdNext, stopped } = fakeBackend();
    const watch = makeWatchFanout({
      ...backend,
      capture: async (_, scope) => ({ roots: scope === "workspace" ? ["/other"] : [] }),
    });
    const active = vi.fn();
    const denied = vi.fn();
    const first = watch("/private", "everywhere", active);
    await first.ready;
    const join = holdNext();
    const second = watch("/private", "workspace", denied);
    await join.entered;
    expect(backend.start).toHaveBeenLastCalledWith("/private", ["/other"], false, true);
    fire("/private");
    const warn = vi.spyOn(log, "warn").mockImplementation(() => {});
    try {
      join.deny(new Error("outside /private"));
      await expect(second.ready).rejects.toThrow("outside");
      expect(JSON.stringify(warn.mock.calls)).not.toContain("/private");
    } finally {
      warn.mockRestore();
    }
    second.dispose();
    fire("/private");
    expect(denied).not.toHaveBeenCalled();
    expect(active).toHaveBeenCalledTimes(2);
    expect(backend.stop).not.toHaveBeenCalled();
    first.dispose();
    await stopped;
    expect(backend.stop).toHaveBeenCalledOnce();
  });

  it("stops a successful start when its only remaining join is refused", async () => {
    const { backend, holdNext, stopped, landed } = fakeBackend();
    const watch = makeWatchFanout(backend);
    const first = watch("/repo", "everywhere", vi.fn());
    await first.ready;
    const join = holdNext();
    const second = watch("/repo", "workspace", vi.fn());
    await join.entered;
    first.dispose();
    join.deny(new Error("outside"));
    await expect(second.ready).rejects.toThrow("outside");
    await stopped;
    expect(landed).toEqual(["start:/repo", "stop:/repo"]);
  });

  it("never confirms an abandoned join that did not get its own check", async () => {
    const { backend, fire, holdNext } = fakeBackend();
    const watch = makeWatchFanout(backend);
    const start = holdNext();
    const first = watch("/repo", "everywhere", vi.fn());
    const cb = vi.fn();
    const abandoned = watch("/repo", "workspace", cb);
    await start.entered;
    abandoned.dispose();
    start.allow();
    await first.ready;
    await expect(abandoned.ready).rejects.toThrow("watch_disposed");
    fire("/repo");
    expect(cb).not.toHaveBeenCalled();
    expect(backend.start).toHaveBeenCalledOnce();
  });

  it("ignores a late refusal after disposal and a new registration with the same callback", async () => {
    const { backend, fire, holdNext, landed } = fakeBackend();
    const watch = makeWatchFanout(backend);
    const cb = vi.fn();
    const first = watch("/repo", "everywhere", vi.fn());
    await first.ready;
    const join = holdNext();
    const old = watch("/repo", "workspace", cb);
    await join.entered;
    fire("/repo");
    first.dispose();
    old.dispose();
    await watch("/repo", "workspace", cb).ready;
    join.deny(new Error("late"));
    await expect(old.ready).rejects.toThrow("late");
    old.dispose();
    fire("/repo");
    expect(cb).toHaveBeenCalledOnce();
    expect(landed).toEqual(["start:/repo", "stop:/repo", "start:/repo"]);
  });

  it("rejects a late join without disturbing the wider owner", async () => {
    const { backend, fire, holdNext } = fakeBackend();
    const check = vi.fn(async () => {});
    const watch = makeWatchFanout({
      ...backend,
      capture: async (_, scope) => scope === "workspace" ? { roots: ["/repo"], check } : { roots: [] },
    });
    const owner = vi.fn();
    await watch("/repo", "everywhere", owner).ready;
    const join = holdNext();
    const change = vi.fn();
    const handle = watch("/repo", "workspace", change);
    await join.entered;
    fire("/repo");
    check.mockRejectedValueOnce(new Error("revoked"));
    join.allow();
    await expect(handle.ready).rejects.toThrow("revoked");
    fire("/repo");
    expect(change).not.toHaveBeenCalled();
    expect(owner).toHaveBeenCalledTimes(2);
    expect(backend.stop).not.toHaveBeenCalled();
  });

  it("withholds a pending event across another change until the final check", async () => {
    const { backend, fire } = fakeBackend();
    const check = vi.fn(async () => {});
    const watch = makeWatchFanout({
      ...backend,
      capture: async () => ({ roots: ["/repo"], check }),
    });
    const delivered = signal();
    const change = vi.fn(delivered.resolve);
    await watch("/repo", "workspace", change).ready;
    const pending = signal();
    const latest = signal();
    const entered = signal();
    check.mockReturnValueOnce(pending.promise).mockImplementationOnce(() => {
      entered.resolve();
      return latest.promise;
    });
    fire("/repo");
    watch.rootsChanged();
    fire("/repo");
    pending.resolve();
    await entered.promise;
    expect(change).not.toHaveBeenCalled();
    latest.resolve();
    await delivered.promise;
    expect(change).toHaveBeenCalledOnce();
  });

  it("retires a revoked workspace watch on deck change without waiting for a file event", async () => {
    const { backend, fire, stopped } = fakeBackend();
    const check = vi.fn(async () => {});
    const watch = makeWatchFanout({
      ...backend,
      capture: async () => ({ roots: ["/repo"], check }),
    });
    const change = vi.fn();
    await watch("/repo", "workspace", change).ready;
    check.mockRejectedValueOnce(new Error("revoked"));
    watch.rootsChanged();
    await stopped;
    watch.rootsChanged();
    fire("/repo");
    expect(change).not.toHaveBeenCalled();
    expect(backend.stop).toHaveBeenCalledOnce();
  });
});
