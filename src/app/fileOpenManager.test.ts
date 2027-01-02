import { describe, expect, it, vi } from "vitest";
import type { FileOpenHandler } from "@keepdeck/plugin-api";
import type { Contribution } from "../plugins/registries/contributions";
import { initialDeckState, type Pane, type Project } from "../domain/deck";
import { createProjectInstance } from "../domain/projectInstance";
import { createDeckStore } from "./deckStore";
import { createFileAccess, createFileOpenManager } from "./fileOpenManager";

const contribution = (
  pluginId: string,
  id: string,
  open: FileOpenHandler["open"],
): Contribution<FileOpenHandler> => ({
  pluginId,
  entry: { id, label: id, open },
});

function manager(handlers: Contribution<FileOpenHandler>[]) {
  const system = vi.fn(async () => {});
  const warn = vi.fn();
  const chain = createFileOpenManager(() => handlers, system, warn);
  return { chain, system, warn };
}

describe("createFileOpenManager", () => {
  it("an empty chain goes straight to the system opener, nothing declined", async () => {
    const { chain, system } = manager([]);
    expect(await chain.open({ path: "/a" })).toEqual({
      via: "system",
      declined: false,
    });
    expect(system).toHaveBeenCalledWith("/a");
  });

  it("the first handler that accepts wins; later ones are never asked", async () => {
    const second = vi.fn(async () => true);
    const { chain, system } = manager([
      contribution("p1", "peek", async () => true),
      contribution("p2", "other", second),
    ]);
    expect(await chain.open({ path: "/a" })).toEqual({
      via: "peek",
      declined: false,
    });
    expect(second).not.toHaveBeenCalled();
    expect(system).not.toHaveBeenCalled();
  });

  it("a decline falls through — to the next handler, then to system", async () => {
    const { chain } = manager([
      contribution("p1", "first", async () => false),
      contribution("p2", "second", async () => true),
    ]);
    expect(await chain.open({ path: "/a" })).toEqual({
      via: "second",
      declined: true,
    });

    const all = manager([contribution("p1", "only", async () => false)]);
    expect(await all.chain.open({ path: "/b" })).toEqual({
      via: "system",
      declined: true,
    });
    expect(all.system).toHaveBeenCalledWith("/b");
  });

  it.each(["new click", "new activation"])("skips system fallback after a %s", async reason => {
    let finish!: (accepted: boolean) => void;
    const previous = contribution("files", "peek", ({ path }) =>
      path === "/old" ? new Promise(resolve => { finish = resolve; }) : Promise.resolve(true));
    const handlers = [previous];
    const { chain, system } = manager(handlers);
    const old = chain.open({ path: "/old" });
    if (reason === "new click") await chain.open({ path: "/new" });
    else handlers[0] = { ...previous };
    finish(false);
    expect(await old).toMatchObject({ via: "superseded" });
    expect(system).not.toHaveBeenCalled();
  });

  it("a throwing handler is logged and treated as a decline — the click still lands", async () => {
    const { chain, system, warn } = manager([
      contribution("p1", "boom", async () => {
        throw new Error("realm died");
      }),
    ]);
    expect(await chain.open({ path: "/a" })).toEqual({
      via: "system",
      declined: true,
    });
    expect(system).toHaveBeenCalledWith("/a");
    expect(warn).toHaveBeenCalledTimes(1);
    expect(warn.mock.calls[0][0]).toContain("p1:boom");
    expect(warn.mock.calls[0][0]).toContain("realm died");
  });

  it("a failing SYSTEM opener rejects — the caller shows the error at the click", async () => {
    const system = vi.fn(async () => {
      throw new Error("no app for this type");
    });
    const chain = createFileOpenManager(() => [], system, vi.fn());
    await expect(chain.open({ path: "/a" })).rejects.toThrow(
      "no app for this type",
    );
  });
});

describe("terminal link ownership", () => {
  const makeProject = (id: string, cwd: string) => ({
    id, folders: [{ id: "root", path: cwd }], name: id, instance: createProjectInstance(), worktreeBaseDir: null, panes: [],
  });

  it("checks the resolved owner before handlers or system fallback and keeps outside links", async () => {
    const project = makeProject("ws", "/a");
    const deck = createDeckStore({ ...initialDeckState, activeId: project.id, projects: [project, makeProject("b", "/b")] });
    const files = createFileAccess(deck);
    const system = vi.fn(async () => {});
    const open = vi.fn(async () => false);
    const entry = contribution("files", "peek", open);
    const resolve = vi.fn(async (path: string) => {
      if (path === "~/missing") throw new Error("gone");
      return path === "~/other" ? "/external" : "/b/file";
    });
    const chain = createFileOpenManager(() => [entry], system, vi.fn(), files, resolve);
    for (const path of ["~/b/file", "/a/../b/file", "/./b/file", "//b/file"]) {
      expect((await chain.open({ path })).via).toBe("superseded");
      expect(resolve).toHaveBeenCalledWith(path);
    }
    await expect(chain.open({ path: "~/missing" })).rejects.toThrow("gone");
    expect(open).not.toHaveBeenCalled();
    expect(system).not.toHaveBeenCalled();
    await chain.open({ path: "~/other" });
    expect(open).toHaveBeenCalledWith({ path: "/external" });
    expect(system).toHaveBeenCalledWith("/external");
    files.dispose();
  });

  it("withholds a late expansion error after the next file gesture", async () => {
    let fail!: (reason: Error) => void;
    const system = vi.fn(async () => {});
    const chain = createFileOpenManager(() => [], system, vi.fn(), undefined,
      () => new Promise<string>((_, reject) => { fail = reject; }));
    const first = chain.open({ path: "~/old" });
    await chain.open({ path: "/new" });
    fail(new Error("gone"));
    expect(await first).toEqual({ via: "superseded", declined: false });
    expect(system.mock.calls).toEqual([["/new"]]);
  });

  it("retires a pending expansion even if the original project returns", async () => {
    const project = makeProject("ws", "/a");
    const deck = createDeckStore({ ...initialDeckState, activeId: project.id, projects: [project, makeProject("b", "/b")] });
    const files = createFileAccess(deck);
    const system = vi.fn(async () => {});
    const chain = createFileOpenManager(() => [], system, vi.fn(), files, async () => "/a/file");
    const slow = chain.open({ path: "~/a/file" });
    deck.dispatch({ type: "selectProject", id: "b" });
    deck.dispatch({ type: "selectProject", id: project.id });
    expect((await slow).via).toBe("superseded");
    expect(system).not.toHaveBeenCalled();
    files.dispose();
  });

  it.each(["tmp", "var", "etc"])("matches macOS /%s names without changing the owner", async alias => {
    const short = "/" + alias;
    const full = "/private" + short;
    const outer = makeProject("ws", short + "/project");
    const inner = makeProject("inner", full + "/project/nested");
    const deck = createDeckStore({ ...initialDeckState, activeId: outer.id, projects: [outer, inner] });
    const files = createFileAccess(deck, "MacIntel");
    expect(files.capture(full + "/project/a").target?.project).toBe(outer.id);
    expect(files.capture(full + "-other/project/a").target).toBeUndefined();
    const system = vi.fn(async () => {});
    const chain = createFileOpenManager(() => [], system, vi.fn(), files);
    const path = short + "/project/nested/a";
    expect((await chain.open({ path })).via).toBe("superseded");
    expect(system).not.toHaveBeenCalled();
    deck.dispatch({ type: "selectProject", id: inner.id });
    expect(files.capture(path).target?.project).toBe(inner.id);
    files.dispose();
  });

  it.each(["Linux x86_64", ""])("keeps /tmp and /private/tmp separate on platform %s", platform => {
    const project = makeProject("ws", "/tmp");
    const deck = createDeckStore({ ...initialDeckState, activeId: project.id, projects: [project] });
    const files = createFileAccess(deck, platform);
    expect(files.capture("/tmp/a").target?.project).toBe(project.id);
    expect(files.capture("/private/tmp/a").target).toBeUndefined();
    files.dispose();
  });

  it("uses only the unique owner in the active project, including nested roots", async () => {
    const outer = makeProject("outer", "/repo");
    const inner = makeProject("inner", "/repo/nested");
    const deck = createDeckStore({ ...initialDeckState, activeId: outer.id, projects: [outer, inner] });
    const files = createFileAccess(deck);
    const system = vi.fn(async () => {});
    const chain = createFileOpenManager(() => [], system, vi.fn(), files);
    const path = "/repo/nested/document";
    expect((await chain.open({ path })).via).toBe("superseded");
    expect(system).not.toHaveBeenCalled();
    expect(files.capture("/repo/nested-other/document").target?.project).toBe(outer.id);
    deck.dispatch({ type: "selectProject", id: inner.id });
    expect(files.capture(path).target?.instance).toBe(inner.instance);
    deck.dispatch({ type: "createProject", project: makeProject("alias", inner.folders[0].path), at: "2026-01-01T00:00:00.000Z" });
    expect(files.capture(path).current()).toBe(false);
    expect((await chain.open({ path: "/outside/document" })).via).toBe("system");
    files.dispose();
  });

  it("retires only overlapping scopes when a temporary nested owner leaves before the answer", async () => {
    const outer = makeProject("ws", "/repo");
    const state = { ...initialDeckState, activeId: outer.id, projects: [outer] };
    const deck = createDeckStore(state);
    const files = createFileAccess(deck, "MacIntel");
    const path = "/repo/nested/file";
    const original = files.capture(path);
    const sibling = files.capture("/repo/nested-other/file");
    const system = vi.fn(async () => {});
    const chain = createFileOpenManager(() => [], system, vi.fn(), files, async () => path);
    const pending = chain.open({ path: "~/file" });
    const nested = makeProject("other", "/repo/nested");
    deck.dispatch({ type: "hydrate", state: { ...state, projects: [outer, nested] } });
    deck.dispatch({ type: "hydrate", state });
    expect((await pending).via).toBe("superseded");
    expect(system).not.toHaveBeenCalled();
    expect(original.current()).toBe(false);
    expect(sibling.current()).toBe(true);
    expect(files.capture(path).current()).toBe(true);
    files.dispose();
  });

  it("coalesces repeated claims and fails closed only for scopes that missed an eviction", () => {
    const outer = makeProject("ws", "/repo");
    const state = { ...initialDeckState, activeId: outer.id, projects: [outer] };
    const deck = createDeckStore(state);
    const files = createFileAccess(deck);
    const visit = (cwd: string) => {
      const nested = makeProject("other", cwd);
      deck.dispatch({ type: "hydrate", state: { ...state, projects: [outer, nested] } });
      deck.dispatch({ type: "hydrate", state });
    };
    const idle = files.capture("/repo/file");
    const shadowed = files.capture("/repo/nested/file");
    for (let i = 0; i < 300; i++) visit("/repo/nested");
    expect(idle.current()).toBe(true);
    expect(shadowed.current()).toBe(false);
    const missed = files.begin();
    for (let i = 0; i < 300; i++) {
      visit("/repo/other-" + i);
      expect(idle.current()).toBe(true);
    }
    expect(missed("/repo/file").current()).toBe(false);
    expect(shadowed.current()).toBe(false);
    expect(files.capture("/repo/file").current()).toBe(true);
    files.dispose();
  });

  it("opens files where a pane still is after its team moved, until the last such pane leaves", () => {
    const pane = (id: string, location?: Pane["location"]): Pane => ({
      id, agentType: "claude", location, start: { kind: "fixed", cwd: "/old" },
      team: { roleId: null, teamId: "team-1", role: "lead" },
    });
    const base = makeProject("ws", "/repo");
    const other = { ...makeProject("other", "/other"), teams: [
      { id: "team-1", name: "b", location: { kind: "attached" as const, cwd: "/other" } },
    ] };
    const deck = createDeckStore({ ...initialDeckState, activeId: base.id, projects: [base] });
    const files = createFileAccess(deck);
    const show = (cwd: string, panes: Pane[], ...rest: Project[]) => {
      const project: Project = { ...base, panes, teams: [{ id: "team-1", name: "a", location: { kind: "attached", cwd } }] };
      deck.dispatch({ type: "hydrate", state: { ...initialDeckState, activeId: base.id, projects: [project, ...rest] } });
    };
    const path = "/old/file";
    show("/old", [pane("p1"), pane("p2")]);
    const before = files.capture(path);
    expect(before.target).toMatchObject({ team: "team-1" });
    expect(before.target?.start).toBeUndefined();

    show("/new", [pane("p1"), pane("p2")]);
    expect(before.current()).toBe(false);
    const held = files.capture(path);
    expect(held.target).toMatchObject({ project: base.id, team: null, start: "/old" });
    expect(files.capture("/older/file").target).toBeUndefined();
    show("/new", [pane("p2")]);
    expect(held.current()).toBe(true);
    show("/new", []);
    expect(held.current()).toBe(false);
    expect(files.capture(path).target).toBeUndefined();
    show("/new", [pane("p2")]);
    expect(held.current()).toBe(false);
    expect(files.capture(path).current()).toBe(true);

    show("/new", [pane("p2")], { ...other, panes: [pane("p3")] });
    expect(files.capture(path).target).toBeUndefined();
    show("/new", [pane("p1", { kind: "remote", endpoint: "host" })]);
    expect(files.capture(path).target).toBeUndefined();
    files.dispose();
  });

  it.each(["switch", "reattach", "replace"])("drops the old assignment after a %s even at the same path", async reason => {
    const project = makeProject("ws", "/repo");
    const other = makeProject("other", "/other");
    const state = { ...initialDeckState, activeId: project.id, projects: [project, other] };
    const deck = createDeckStore(state);
    const files = createFileAccess(deck);
    const path = "/repo/file";
    const original = files.capture(path);
    expect(original.current()).toBe(true);
    let finish!: (value: boolean) => void;
    const entry = contribution("files", "peek", () => new Promise(resolve => { finish = resolve; }));
    const system = vi.fn(async () => {});
    const chain = createFileOpenManager(() => [entry], system, vi.fn(), files);
    const slow = chain.open({ path });
    if (reason === "switch") {
      deck.dispatch({ type: "selectProject", id: other.id });
      deck.dispatch({ type: "selectProject", id: project.id });
    } else if (reason === "reattach") {
      deck.dispatch({ type: "hydrate", state: { ...state, projects: [{ ...project, folders: [{ id: "root", path: "/tmp/other" }] }] } });
      deck.dispatch({ type: "hydrate", state });
    } else {
      deck.dispatch({ type: "hydrate", state: { ...state, projects: [makeProject(project.id, project.folders[0].path)] } });
    }
    finish(false);
    expect((await slow).via).toBe("superseded");
    expect(system).not.toHaveBeenCalled();
    expect(original.current()).toBe(false);
    expect(files.capture(path).current()).toBe(true);
    files.dispose();
  });
});
