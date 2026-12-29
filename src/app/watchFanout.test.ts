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
    const watch = makeWatchFanout(backend, (scope) => scope === "workspace" ? ["/other"] : []);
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
    const watch = makeWatchFanout(backend, (scope) => scope === "workspace" ? ["/other"] : []);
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

  it("rechecks live roots after both registration and join before settling ready", async () => {
    const { backend, fire, holdNext, stopped } = fakeBackend();
    const roots = ["/one"];
    const watch = makeWatchFanout(backend, () => roots);
    const start = holdNext();
    const join = holdNext();
    const final = holdNext();
    const change = vi.fn();
    const handle = watch("/repo", "workspace", change);
    const ready = vi.fn();
    void handle.ready.then(ready, ready);
    await start.entered;
    roots[0] = "/two";
    start.allow();
    await join.entered;
    roots.length = 0;
    fire("/repo");
    join.allow();
    await final.entered;
    expect(ready).not.toHaveBeenCalled();
    expect(backend.start.mock.calls).toEqual([
      ["/repo", ["/one"], false, false],
      ["/repo", ["/two"], false, true],
      ["/repo", [], false, true],
    ]);
    final.deny(new Error("revoked"));
    await expect(handle.ready).rejects.toThrow("revoked");
    await stopped;
    expect(change).not.toHaveBeenCalled();
  });

  it("checks a new root set on delivery once and buffers events through another change", async () => {
    const { backend, fire, holdNext } = fakeBackend();
    let roots = ["/repo"];
    const watch = makeWatchFanout(backend, () => roots);
    const delivered = signal();
    const change = vi.fn(delivered.resolve);
    await watch("/repo", "workspace", change).ready;
    const pending = holdNext();
    const latest = holdNext();
    roots = ["/repo", "/two"];
    fire("/repo");
    await pending.entered;
    roots = ["/repo", "/three"];
    watch.rootsChanged();
    fire("/repo");
    pending.allow();
    await latest.entered;
    expect(change).not.toHaveBeenCalled();
    expect(backend.start).toHaveBeenLastCalledWith("/repo", roots, false, true);
    latest.allow();
    await delivered.promise;
    expect(change).toHaveBeenCalledOnce();
    fire("/repo");
    expect(change).toHaveBeenCalledTimes(2);
    expect(backend.start).toHaveBeenCalledTimes(3);
  });

  it("retires a revoked workspace watch on deck change without waiting for a file event", async () => {
    const { backend, fire, stopped, holdNext } = fakeBackend();
    let roots = ["/repo"];
    const watch = makeWatchFanout(backend, () => roots);
    const change = vi.fn();
    await watch("/repo", "workspace", change).ready;
    const join = holdNext();
    roots = [];
    watch.rootsChanged();
    await join.entered;
    fire("/repo");
    join.deny(new Error("revoked"));
    await stopped;
    roots = ["/repo"];
    watch.rootsChanged();
    fire("/repo");
    expect(change).not.toHaveBeenCalled();
    expect(backend.stop).toHaveBeenCalledOnce();
    expect(backend.start).toHaveBeenCalledTimes(2);
  });

  it("projects roots once per scope per broadcast and ignores equivalent sets", async () => {
    const { backend, fire } = fakeBackend();
    let roots = ["/repo", "/other"];
    const project = vi.fn(() => roots);
    const watch = makeWatchFanout(backend, project);
    const cb = vi.fn();
    await Promise.all(["/repo", "/repo", "/other"].map((p) => watch(p, "workspace", cb).ready));
    project.mockClear();
    roots = ["/other", "/repo", "/repo"];
    watch.rootsChanged();
    expect(project).toHaveBeenCalledOnce();
    expect(cb).not.toHaveBeenCalled();
    fire("/repo");
    expect(project).toHaveBeenCalledTimes(2);
    expect(cb).toHaveBeenCalledTimes(2);
    expect(backend.start).toHaveBeenCalledTimes(3);
  });
});
