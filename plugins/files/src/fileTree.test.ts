import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { FsEntry, VisibleView } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import { inertPorts, fsOf } from "./filesPorts.test-support";
import { createFileTree, type FileTree } from "./fileTree";

const facts: VisibleView = {
  place: "panel", interactive: true, selectedPaneId: null,
  workspace: {
    id: "ws", instance: "one", name: "work", cwd: "/a", teams: [],
    panes: [{ id: "other", name: "worktree", cwd: "/b", agentType: "stub" }],
  },
  places: [{ id: "b#1", cwd: "/b" }, { id: "a#1", cwd: "/a" }],
};
const hidden = { place: "hidden" } as const;
const file: FsEntry = { name: "a.ts", path: "/a/src/a.ts", kind: "file" };
const dir: FsEntry = { name: "src", path: "/a/src", kind: "dir" };

function deferredFs() {
  const pending = new Map<string, { resolve(entries: FsEntry[]): void; reject(error: Error): void }>();
  const live = new Set<() => void>();
  const readDir = vi.fn((path: string) => new Promise<FsEntry[]>((resolve, reject) => {
    pending.set(path, { resolve, reject });
  }));
  const watch = vi.fn((_path: string, change: () => void) => {
    live.add(change);
    return { ready: Promise.resolve(), dispose: () => { live.delete(change); } };
  });
  return { readDir, watch, live, request: (path: string) => present(pending.get(path), path) };
}

describe("Files view lifetime", () => {
  let fs: ReturnType<typeof deferredFs>;
  let tree: FileTree;
  const warn = vi.fn();
  const current = () => present(tree.getSnapshot(), "visible tree");
  beforeEach(() => {
    warn.mockReset();
    fs = deferredFs();
    tree = createFileTree(facts, inertPorts({
      services: { fs: fsOf(fs), opener: inertPorts().services.opener },
      log: { info: vi.fn(), warn, error: vi.fn() },
    }));
  });
  afterEach(() => {
    tree.dispose();
    vi.useRealTimers();
    expect(fs.live.size).toBe(0);
  });

  it("uses the current pane before reading on return and retains a manual pick until it disappears", async () => {
    tree.update(hidden);
    const selected = { ...facts, selectedPaneId: "other" };
    tree.update(selected);
    expect(fs.readDir.mock.calls).toEqual([["/a"], ["/b"]]);
    fs.request("/a").resolve([dir]);
    fs.request("/b").resolve([]);
    await Promise.resolve();
    expect(current().state.nodes[dir.path]).toBeUndefined();
    expect(fs.live.size).toBe(1);
    tree.pick("a#1");
    tree.update(hidden);
    tree.update(selected);
    expect(fs.readDir).toHaveBeenLastCalledWith("/a");
    tree.pick("b#1");
    tree.update(hidden);
    tree.update({ ...facts, workspace: { ...facts.workspace, panes: [] }, places: [{ id: "a#1", cwd: "/a" }] });
    expect(fs.readDir).toHaveBeenLastCalledWith("/a");
  });

  it("reads none of several folders until one is picked, and nothing through an attachment that ended", () => {
    const a = { id: "a#1", cwd: "/a" }, b = { id: "b#1", cwd: "/b" };
    // As the host tells it: a project's only folder is also its own.
    const project = (...places: NonNullable<VisibleView["places"]>): VisibleView => ({
      ...facts, places, workspace: { ...facts.workspace, cwd: places.length === 1 ? places[0].cwd : undefined, panes: [] },
    });
    fs.readDir.mockClear();
    tree.update(project(a, b));
    expect(current()).toMatchObject({ target: undefined, targets: [{ value: "a#1" }, { value: "b#1" }] });
    expect(fs.readDir).not.toHaveBeenCalled();
    tree.pick("b#1");
    tree.update(hidden);
    tree.update(project(b, a));
    expect(fs.readDir.mock.calls).toEqual([["/b"], ["/b"]]);
    // Without B the only folder left is shown, until B comes back beside it.
    tree.update(project(a));
    expect(current().target).toBe("a#1");
    tree.update(project(a, { ...b, id: "b#2" }));
    expect(current().target).toBeUndefined();
    // The only folder, attached again at its path, is read anew.
    fs.readDir.mockClear();
    tree.update(project(a));
    tree.update(project({ ...a, id: "a#2" }));
    expect(fs.readDir.mock.calls).toEqual([["/a"], ["/a"]]);
    // A click on it while it is shown is a choice like any other.
    tree.pick("a#2");
    tree.update(project(b, { ...a, id: "a#2" }));
    expect(current().target).toBe("a#2");
    expect(fs.readDir).toHaveBeenCalledTimes(2);
  });

  it("drops queued changes, late successes and failures through repeated hides and disposal", async () => {
    vi.useFakeTimers();
    for (let cycle = 0; cycle < 2; cycle++) {
      fs.request("/a").resolve([dir]);
      await Promise.resolve();
      const change = present([...fs.live][0], "watch callback");
      change();
      tree.toggle(dir.path);
      const late = fs.request(dir.path);
      tree.update(hidden);
      expect(tree.getSnapshot()).toBeNull();
      expect(fs.live.size).toBe(0);
      change();
      expect(vi.getTimerCount()).toBe(0);
      tree.update(facts);
      if (cycle) late.reject(new Error("stale"));
      else late.resolve([file]);
      await Promise.resolve();
      expect(fs.live.size).toBe(0);
      expect(current().state.nodes[file.path]).toBeUndefined();
      expect(warn).not.toHaveBeenCalled();
      // On the next cycle, expand the directory by hand again.
      if (!cycle) {
        fs.request("/a").resolve([]);
        await Promise.resolve();
        tree.refresh();
      }
    }
    tree.dispose();
    fs.request("/a").resolve([dir]);
    await Promise.resolve();
    expect(tree.getSnapshot()).toBeNull();
  });

  it("preserves navigation through a failed listing and falls back only after a confirmed deletion", async () => {
    fs.request("/a").resolve([dir]);
    await Promise.resolve();
    tree.toggle(dir.path);
    fs.request(dir.path).resolve([file]);
    await Promise.resolve();
    tree.select(file.path);
    const anchor = { key: file.path, top: 24, by: 2, group: null };
    tree.onPlace(anchor);
    tree.update(hidden);
    tree.update(facts);
    fs.request("/a").resolve([dir]);
    await Promise.resolve();
    fs.request(dir.path).reject(new Error("offline"));
    await Promise.resolve();
    expect(current().cursor).toBe(file.path);
    expect(current().goTo).toBeNull();
    tree.onPlace({ ...anchor, key: dir.path });
    tree.refresh();
    fs.request("/a").resolve([dir]);
    fs.request(dir.path).resolve([file]);
    await Promise.resolve();
    expect(current().goTo).toEqual(anchor);
    expect(current().state.nodes[dir.path].expanded).toBe(true);
    tree.refresh();
    const stale = fs.request(dir.path);
    tree.refresh();
    fs.request(dir.path).resolve([]);
    stale.resolve([file]);
    await Promise.resolve();
    expect(current().cursor).toBe(dir.path);
    expect(current().state.nodes[file.path]).toBeUndefined();
    fs.request("/a").resolve([{ ...dir, kind: "file" }]);
    await Promise.resolve();
    expect(fs.live.size).toBe(1);
    expect(current().state.nodes[dir.path].expanded).toBe(false);
  });

  it("reconciles an aliased root and accepts scroll after a deletion despite an unrelated error", async () => {
    const first = { ...dir, path: "/private/a/src" };
    const second = { ...dir, name: "lib", path: "/private/a/lib" };
    const item = { ...file, path: "/private/a/src/a.ts" };
    fs.request("/a").resolve([first, second]);
    await Promise.resolve();
    tree.toggle(first.path);
    tree.toggle(second.path);
    fs.request(first.path).resolve([item]);
    fs.request(second.path).resolve([]);
    await Promise.resolve();
    tree.select(item.path);
    const anchor = { key: item.path, group: null, by: 4, top: 26 };
    tree.onPlace(anchor);
    tree.update(hidden);
    tree.update(facts);
    fs.request("/a").resolve([second]);
    await Promise.resolve();
    fs.request(second.path).reject(new Error("offline"));
    await Promise.resolve();
    expect(current().cursor).toBeNull();
    expect(current().goTo).toEqual(anchor);
    const next = { ...anchor, key: second.path, top: 4 };
    tree.onPlace(next);
    expect(tree.currentPlace()).toEqual(next);
    tree.update(hidden);
    tree.update(facts);
    fs.request("/a").resolve([first, second]);
    await Promise.resolve();
    expect(current().state.nodes[first.path].expanded).toBe(false);
  });

  it("retries refused watches and ignores refusal from a previous visit", async () => {
    let reject!: (error: Error) => void;
    fs.watch.mockImplementationOnce(() => ({
      ready: new Promise<void>((_, fail) => { reject = fail; }), dispose: vi.fn(),
    }));
    fs.request("/a").resolve([]);
    await Promise.resolve();
    tree.update(hidden);
    tree.update(facts);
    reject(new Error("stale"));
    const dispose = vi.fn();
    fs.watch.mockImplementationOnce(() => ({
      ready: Promise.reject(new Error("watch limit for /private/target")), dispose,
    }));
    fs.request("/a").resolve([]);
    await Promise.resolve();
    await Promise.resolve();
    expect(dispose).toHaveBeenCalledOnce();
    expect(warn).toHaveBeenCalledExactlyOnceWith("Directory watch refused");
    tree.refresh();
    fs.request("/a").resolve([]);
    await Promise.resolve();
    expect(current().state.nodes["/a"].loading).toBe(false);
    expect(fs.live.size).toBe(1);
  });

  it("keeps paths out of synchronous watch and cleanup failures", async () => {
    fs.watch.mockImplementationOnce(() => { throw new Error("denied /private/target"); });
    fs.request("/a").resolve([]);
    await Promise.resolve();
    expect(warn).toHaveBeenCalledExactlyOnceWith("Directory watch refused");

    fs.watch.mockImplementationOnce(() => ({
      ready: Promise.resolve(),
      dispose() { throw new Error("cannot stop /private/target"); },
    }));
    tree.refresh();
    fs.request("/a").resolve([]);
    await Promise.resolve();
    tree.update(hidden);
    expect(warn.mock.calls).toEqual([
      ["Directory watch refused"],
      ["Directory watch cleanup failed"],
    ]);
  });
});
