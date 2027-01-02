import { beforeEach, describe, expect, it, vi } from "vitest";

/**
 * The invoke-key contract with src-tauri/src/skills.rs. Every other skills
 * test mocks THIS module, so nothing else exercises the actual command
 * names and argument keys — and a silent key mismatch already shipped once
 * (`worktreeRoots` vs `roots`: every stage call failed, panes spawned
 * without skills). Same guard idiom as notify.test.ts: mock the tauri
 * boundary, run the real module, pin the exact wire calls. Keys here are
 * the camelCase forms Tauri maps onto the Rust params (projectId → project_id) —
 * skills commands take TOP-LEVEL params (Tauri converts case), unlike
 * pty_open's spec STRUCT (raw serde), whose pins live in the PTY feature's
 * wire.rs. Copy
 * the matching pattern when adding a command.
 */
const tauri = vi.hoisted(() => ({
  // Signature declared so `mock.lastCall` is typed — the round-trip case below
  // reads the argument object back off it.
  invoke: vi.fn(
    async (_command: string, _args?: Record<string, unknown>): Promise<unknown> => null,
  ),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke }));

import { sameSkillScope, skillScopeOf } from "../domain/skills";
import { ipcSkillsStorage } from "./skillsStorage";
import {
  deleteSkill,
  fetchSkills,
  renameSkill,
  saveSkill,
  stageSkills,
} from "./skills";
import { recordOf } from "../testing/values.test-support";


function wireSkillScope(value: unknown): {
  scope: "global" | "project" | "bundled";
  projectId: string | null;
} {
  const record = recordOf(value, "invoke args");
  if (record.scope !== "global" && record.scope !== "project" && record.scope !== "bundled") {
    throw new Error("unexpected skill scope");
  }
  if (record.projectId !== null && typeof record.projectId !== "string") {
    throw new Error("unexpected skill project id");
  }
  return { scope: record.scope, projectId: record.projectId };
}

describe("the skills invoke-key contract", () => {
  beforeEach(() => {
    tauri.invoke.mockClear();
    tauri.invoke.mockResolvedValue(null);
  });

  it("pins every command name and argument key", async () => {
    tauri.invoke.mockResolvedValueOnce([]);
    await fetchSkills();
    expect(tauri.invoke).toHaveBeenLastCalledWith("skills_list");

    await saveSkill({ kind: "global" }, "review", "content", false, null);
    expect(tauri.invoke).toHaveBeenLastCalledWith("skills_save", {
      scope: "global",
      projectId: null,
      name: "review",
      content: "content",
      expectNew: false,
      writer: null,
    });

    // A create says so, and the backend refuses a name already taken — the
    // guard that survives a library the dialog could not read. An agent's
    // write names it, as the store's gate reads a writer.
    await saveSkill({ kind: "global" }, "fresh", "content", true, { project: "ws-2", pane: "pane-4" });
    expect(tauri.invoke).toHaveBeenLastCalledWith("skills_save", {
      scope: "global",
      projectId: null,
      name: "fresh",
      content: "content",
      expectNew: true,
      writer: { projectId: "ws-2", team: null, pane: "pane-4" },
    });

    await deleteSkill({ kind: "project", projectId: "ws-2" }, "review", null);
    expect(tauri.invoke).toHaveBeenLastCalledWith("skills_delete", {
      scope: "project",
      projectId: "ws-2",
      name: "review",
      writer: null,
    });

    await renameSkill({ kind: "global" }, "old", "new", null);
    expect(tauri.invoke).toHaveBeenLastCalledWith("skills_rename", {
      scope: "global",
      projectId: null,
      from: "old",
      to: "new",
      writer: null,
    });

    const excluded = [{ scope: "global" as const, projectId: null, name: "bare" }];
    await stageSkills("ws-1", excluded);
    expect(tauri.invoke).toHaveBeenLastCalledWith("skills_stage", {
      projectId: "ws-1",
      excluded,
    });
  });

  it("a failed stage THROWS — it is not 'no skills'", async () => {
    // Read as null, a failure looked like an empty library and was remembered
    // as one until the user edited a skill (task-568).
    tauri.invoke.mockRejectedValue(new Error("boom"));
    await expect(stageSkills("ws-1", [])).rejects.toThrow("boom");
  });

  it("the library read THROWS rather than degrading to an empty library", async () => {
    // There is deliberately no swallowing wrapper any more. "Empty" and
    // "unreadable" are different answers, and the create path's collision
    // check is derived from the list: reported as empty, every name looks
    // free and a create writes over the skill it collided with.
    tauri.invoke.mockRejectedValue(new Error("boom"));
    await expect(fetchSkills()).rejects.toThrow("boom");
  });

  it("save, delete and rename surface their failures", async () => {
    tauri.invoke.mockRejectedValue(new Error("boom"));
    await expect(saveSkill({ kind: "global" }, "x", "c", false, null)).rejects.toThrow(
      "boom",
    );
    await expect(deleteSkill({ kind: "global" }, "x", null)).rejects.toThrow("boom");
    await expect(renameSkill({ kind: "global" }, "a", "b", null)).rejects.toThrow("boom");
  });

  it("a scope survives the round trip through the wire, both kinds", async () => {
    // `wire` here and `skillScopeOf` in the domain are exact inverses living in
    // different modules; only the reverse half had a test, so a change to the
    // wire values could have met itself again only inside Rust.
    for (const scope of [
      { kind: "global" },
      { kind: "project", projectId: "ws-1" },
    ] as const) {
      await deleteSkill(scope, "review", null);
      const sent = wireSkillScope(tauri.invoke.mock.lastCall?.[1]);
      expect(sameSkillScope(skillScopeOf(sent), scope), scope.kind).toBe(true);
    }
    // And the global arm sends null, never "" — an empty id is the domain's
    // marker for a MALFORMED row, so sending one would manufacture exactly the
    // thing `skillScopeOf` exists to keep out of every live library.
    await deleteSkill({ kind: "global" }, "review", null);
    expect(tauri.invoke.mock.lastCall?.[1]).toMatchObject({ projectId: null });
  });

  it("the storage adapter points each verb at the command its name promises", async () => {
    // Nothing else pins this: the library's suite injects a fake storage, so a
    // swapped field (`rename: deleteSkill`) has the same signature, compiles,
    // and shows up only against the real backend.
    expect(ipcSkillsStorage.save).toBe(saveSkill);
    expect(ipcSkillsStorage.rename).toBe(renameSkill);
    expect(ipcSkillsStorage.remove).toBe(deleteSkill);
  });

  it("the adapter reads the wire's scope columns into a scope, both kinds", async () => {
    // `fetch` is the one verb that is not a bare re-export: the DTO's
    // `scope`/`projectId` pair stops HERE, so nothing above the adapter carries the
    // wire's shape. This is the forward half of the round trip pinned above.
    tauri.invoke.mockResolvedValueOnce([
      { scope: "global", projectId: null, name: "review", content: "a" },
      { scope: "project", projectId: "ws-1", name: "review", content: "b" },
    ]);

    expect(await ipcSkillsStorage.fetch()).toEqual([
      { scope: { kind: "global" }, name: "review", content: "a" },
      { scope: { kind: "project", projectId: "ws-1" }, name: "review", content: "b" },
    ]);
    expect(tauri.invoke).toHaveBeenLastCalledWith("skills_list");
  });
});

describe("the bundled scope at the IPC boundary", () => {
  it("a bundled scope on a MUTATION throws — the programming-error backstop", async () => {
    // The TS door never issues a bundled mutation (the editor routes
    // bundled rows to the viewer; the Rust side owns the real refusal);
    // this pin keeps the mapper's loud failure deliberate.
    await expect(
      saveSkill({ kind: "bundled" }, "artifacts", "x", true, null),
    ).rejects.toThrow(/bundled skills ship with KeepDeck/);
    await expect(
      deleteSkill({ kind: "bundled" }, "artifacts", null),
    ).rejects.toThrow(/bundled skills ship with KeepDeck/);
    await expect(
      renameSkill({ kind: "bundled" }, "a", "b", null),
    ).rejects.toThrow(/bundled skills ship with KeepDeck/);
    // Nothing crossed the wire (the list call is a prior test's residue —
    // clear and assert from clean).
    tauri.invoke.mockClear();
    await expect(
      saveSkill({ kind: "bundled" }, "artifacts", "x", true, null),
    ).rejects.toThrow(/bundled skills ship with KeepDeck/);
    expect(tauri.invoke).not.toHaveBeenCalled();
  });

  it("a bundled row ARRIVES from the wire and maps to the third kind", async () => {
    tauri.invoke.mockResolvedValueOnce([
      { scope: "bundled", projectId: null, name: "artifacts", content: "x" },
      { scope: "global", projectId: null, name: "artifacts", content: "user's" },
    ]);
    const rows = await ipcSkillsStorage.fetch();
    expect(rows[0].scope).toEqual({ kind: "bundled" });
    expect(rows[1].scope).toEqual({ kind: "global" });
    // Old-shape rows ride untouched — the union the editor sections on.
    expect(rows).toHaveLength(2);
  });
});

describe("the stage wire keeps its views apart from its report", () => {
  it("skills_stage answers the views, exactly their shape, beside what it trimmed", async () => {
    // THE SEAM PIN. `StagedSkillsViews` in spawnSpecs/plan.ts is a
    // structural copy of the views' shape, and a structural copy does not
    // break when the original grows — it just silently stops carrying the
    // new field. So the views keep exactly `dir` and `skills`, and what the
    // stage could not hand out whole rides BESIDE them, never inside: the
    // seam is never asked to carry what it cannot.
    const trim = { scope: "global", skill: "a", kind: "link-out", path: "lib", count: 1 };
    tauri.invoke.mockResolvedValueOnce({
      view: { dir: "/s", skills: [{ name: "a", content: "---\ndescription: a\n---\n" }] },
      trims: [trim],
    });

    const stage = await stageSkills("ws-1", []);

    expect(tauri.invoke).toHaveBeenCalledWith("skills_stage", {
      projectId: "ws-1",
      excluded: [],
    });
    expect(Object.keys(stage).sort()).toEqual(["trims", "view"]);
    expect(stage.view && Object.keys(stage.view).sort()).toEqual(["dir", "skills"]);
    expect(stage.trims).toEqual([trim]);
  });
});
