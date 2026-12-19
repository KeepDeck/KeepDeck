import { mkdirSync, mkdtempSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { parse } from "yaml";
import { locationSkills, parseSkill, type Domain, type Skill } from "../resources/keepdeck-plugin/shared-skills.js";

beforeEach(() => {
  // The host test also exercises Bun.YAML in the real OpenCode server.
  vi.stubGlobal("Bun", { YAML: { parse } });
});
afterEach(() => { vi.unstubAllGlobals(); });

it("keeps the manifest's name, invocation policy, body and asset path under its directory id", () => {
  const path = "/staging/one/skills/review/SKILL.md";
  const file = [
    "---", "name: reviewer", "description: >-", "  Reviews a", "  proposed change",
    "disable-model-invocation: true", "---", "Use ./notes.txt", "",
  ].join("\r\n");
  expect(parseSkill("review", path, file)).toEqual({
    id: "review", name: "reviewer", description: "Reviews a proposed change", autoinvoke: false,
    path, content: "Use ./notes.txt\r\n",
  });
  const override = file.replace("disable-model", "metadata:\n  opencode/autoinvoke: yes\ndisable-model");
  expect(parseSkill("review", path, override).autoinvoke).toBe(true);
  expect(parseSkill("review", path, "---\ndescription: When: risky\n---\nBody").description).toBe("When: risky");
});

it("refreshes replaced views and clears ambiguous or disconnected locations", async () => {
  const root = mkdtempSync(join(tmpdir(), "kd-skills-"));
  const stage = (workspace: string, value: string) => {
    const dir = join(root, workspace, "skills");
    mkdirSync(join(dir, "test"), { recursive: true });
    writeFileSync(join(dir, "test", "SKILL.md"), "---\ndescription: " + value + "\n---\n" + value);
    return dir;
  };
  try {
    let edit: Parameters<Domain["transform"]>[0] | undefined;
    const visible: Skill[] = [];
    const reload = vi.fn(async () => {
      visible.length = 0;
      edit?.({ add: (skill) => visible.push(skill) });
    });
    const registry = await locationSkills({ transform: async (cb) => { edit = cb; }, reload });
    const a = stage("one", "alpha");
    const b = stage("two", "bravo");
    registry.update([a, a]);
    await registry.ready();
    expect(visible.map((skill) => skill.content)).toEqual(["alpha"]);
    await registry.ready();
    expect(reload).toHaveBeenCalledOnce();
    renameSync(a, join(root, "retired"));
    stage("one", "updated");
    await registry.ready();
    expect(visible.map((skill) => skill.content)).toEqual(["updated"]);
    registry.update([a, b]);
    await registry.ready();
    expect(visible).toEqual([]);
    registry.update([a]);
    registry.update([b]);
    await registry.ready();
    expect(visible.map((skill) => skill.content)).toEqual(["bravo"]);
    registry.update([]);
    await registry.ready();
    expect(visible).toEqual([]);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
