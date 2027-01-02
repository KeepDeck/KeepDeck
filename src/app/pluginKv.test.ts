import { describe, expect, it, vi } from "vitest";
import type { Project } from "../domain/deck";
import { createProjectInstance } from "../domain/projectInstance";
import { makeGlobalKvStub, makeProjectKv, type DeckAccess } from "./pluginKv";

const makeProject = (id: string, plugins?: Record<string, unknown>): Project => ({
  id,
  instance: createProjectInstance(),
  name: id,
  folders: [{ id: "root", path: `/tmp/${id}` }],
  worktreeBaseDir: null,
  panes: [],
  ...(plugins && { plugins }),
});
const ref = (project: Project) => ({
  id: project.id,
  instance: project.instance,
});
const isString = (value: unknown): value is string => typeof value === "string";
const isBoolean = (value: unknown): value is boolean => typeof value === "boolean";
const acceptAny = (_value: unknown): _value is unknown => true;

function access(projects: Project[]): DeckAccess & {
  setPluginSlot: ReturnType<typeof vi.fn>;
} {
  return { projects: () => projects, setPluginSlot: vi.fn() };
}

describe("makeProjectKv", () => {
  it("reads a key out of the plugin's slot", async () => {
    const project = makeProject("w1", { "keepdeck.sample": { note: "hi" } });
    const a = access([project]);
    const kv = makeProjectKv(a, "keepdeck.sample", ref(project));
    expect(await kv.get("note", isString)).toBe("hi");
    expect(await kv.get("missing", isString)).toBeUndefined();
  });

  it("answers undefined for an unknown project or foreign slot", async () => {
    const project = makeProject("w1", { other: { note: "x" } });
    const a = access([project]);
    expect(
      await makeProjectKv(a, "keepdeck.sample", ref(project)).get("note", isString),
    ).toBeUndefined();
    expect(
      await makeProjectKv(a, "keepdeck.sample", {
        id: "gone",
        instance: "gone-instance",
      }).get("note", isString),
    ).toBeUndefined();
  });

  it("set spreads the new key over the existing slot", async () => {
    const project = makeProject("w1", { p: { keep: 1 } });
    const a = access([project]);
    await makeProjectKv(a, "p", ref(project)).set("added", 2);
    expect(a.setPluginSlot).toHaveBeenCalledWith(
      "w1",
      project.instance,
      "p",
      { keep: 1, added: 2 },
    );
  });

  it("delete drops the key, and deleting the last key deletes the slot", async () => {
    const first = makeProject("w1", { p: { one: 1, two: 2 } });
    const a = access([first]);
    await makeProjectKv(a, "p", ref(first)).delete("one");
    expect(a.setPluginSlot).toHaveBeenCalledWith(
      "w1",
      first.instance,
      "p",
      { two: 2 },
    );

    const last = makeProject("w1", { p: { last: 1 } });
    const b = access([last]);
    await makeProjectKv(b, "p", ref(last)).delete("last");
    expect(b.setPluginSlot).toHaveBeenCalledWith(
      "w1",
      last.instance,
      "p",
      undefined,
    );
  });

  it("reads through the accessor LIVE — a later state is visible to an old kv", async () => {
    let current = [makeProject("w1")];
    const a: DeckAccess = {
      projects: () => current,
      setPluginSlot: vi.fn(),
    };
    const kv = makeProjectKv(a, "p", ref(current[0]));
    expect(await kv.get("k", acceptAny)).toBeUndefined();
    current = [{ ...current[0], plugins: { p: { k: "now" } } }];
    expect(await kv.get("k", acceptAny)).toBe("now");
  });

  it("reads a stored value the caller's guard refuses as undefined", async () => {
    const project = makeProject("w1", { "keepdeck.sample": { note: 1 } });
    const a = access([project]);
    const kv = makeProjectKv(a, "keepdeck.sample", ref(project));
    expect(await kv.get("note", isString)).toBeUndefined();
  });

  it("never attaches a stale handle to a project that reuses its id", async () => {
    let current = [makeProject("ws-3", { p: { old: true } })];
    const setPluginSlot = vi.fn();
    const a: DeckAccess = { projects: () => current, setPluginSlot };
    const stale = makeProjectKv(a, "p", ref(current[0]));

    current = [makeProject("ws-3", { p: { fresh: true } })];

    expect(await stale.get("old", isBoolean)).toBeUndefined();
    await stale.set("leak", true);
    await stale.delete("fresh");
    expect(setPluginSlot).not.toHaveBeenCalled();
  });
});

describe("makeGlobalKvStub", () => {
  it("reads as empty and rejects writes loudly", async () => {
    const warn = vi.fn();
    const kv = makeGlobalKvStub(warn);
    expect(await kv.get("k", acceptAny)).toBeUndefined();
    await expect(kv.set("k", 1)).rejects.toThrow("not implemented");
    await expect(kv.delete("k")).rejects.toThrow("not implemented");
    expect(warn).toHaveBeenCalledTimes(2);
  });
});
