import { chmodSync, mkdirSync, symlinkSync, mkdtempSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, expect, it, onTestFinished, vi } from "vitest";
import { parse } from "yaml";
import { skillGate } from "../resources/keepdeck-plugin/shared-panel.js";
import { channelPath } from "../resources/keepdeck-plugin/shared-channel.js";
import { locationSkills, parseSkill, type Domain, type Skill } from "../resources/keepdeck-plugin/shared-skills.js";

beforeEach(() => {
  // The host test also exercises Bun.YAML in the real OpenCode server.
  vi.stubGlobal("Bun", { YAML: { parse } });
});
afterEach(() => { vi.unstubAllGlobals(); });

it("uses one server channel for a directory, its normalized path and a symlink", () => {
  const root = mkdtempSync(join(tmpdir(), "kd-alias-"));
  onTestFinished(() => rmSync(root, { recursive: true, force: true }));
  const project = join(root, "project");
  mkdirSync(project);
  symlinkSync(project, join(root, "alias"));
  expect(channelPath(join(root, "alias"), root)).toBe(channelPath(project, root));
  expect(channelPath(root + "/project/../project/.", root)).toBe(channelPath(project, root));
  expect(channelPath(root, root)).not.toBe(channelPath(project, root));
});

it("holds input until admitted and keeps it blocked through a reconnect conflict", async () => {
  const release = vi.fn();
  const push = vi.fn(() => release);
  const dispatch = vi.fn();
  let dismiss = () => {};
  const alert = vi.fn(() => new Promise<void>((done) => { dismiss = done; }));
  const gate = skillGate({ keymap: { mode: { push }, dispatch }, ui: { dialog: { alert } } });
  gate.set("waiting");
  gate.set("waiting");
  expect(push).toHaveBeenCalledOnce();
  expect(release).not.toHaveBeenCalled();
  expect(gate.isOpen()).toBe(false);
  gate.set("ready");
  expect(release).toHaveBeenCalledOnce();
  expect(gate.isOpen()).toBe(true);
  gate.set("waiting");
  expect(gate.isOpen()).toBe(false);
  gate.set("conflict");
  expect(push).toHaveBeenCalledTimes(2);
  expect(release).toHaveBeenCalledOnce();
  expect(alert).toHaveBeenCalledWith(expect.objectContaining({ message: expect.stringContaining("worktree") }));
  expect(dispatch).not.toHaveBeenCalled();
  dismiss();
  await Promise.resolve();
  expect(dispatch).toHaveBeenCalledWith("app.exit");
  gate.stop();
  expect(release).toHaveBeenCalledTimes(2);
});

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

async function fixture() {
  const root = mkdtempSync(join(tmpdir(), "kd-skills-"));
  const stage = (workspace: string, value: string) => {
    const dir = join(root, workspace, "skills");
    mkdirSync(join(dir, "test", "files"), { recursive: true });
    writeFileSync(join(dir, "test", "SKILL.md"), "---\ndescription: " + value + "\n---\n" + value);
    writeFileSync(join(dir, "test", "files", "asset"), "one");
    return dir;
  };
  let edit: Parameters<Domain["transform"]>[0] | undefined;
  const visible: Skill[] = [];
  const reload = vi.fn(async () => {
    visible.length = 0;
    edit?.({ add: (skill) => visible.push(skill) });
  });
  const registry = await locationSkills({ transform: async (cb) => { edit = cb; }, reload });
  const claim = (dir: string | null) => {
    const report = vi.fn();
    const release = registry.claim(dir, report);
    return { release, report };
  };
  return { root, stage, claim, ready: registry.ready, visible, reload };
}

it("keeps the first view on conflict, and releases it only with its last terminal", async () => {
  const { root, stage, claim, ready, visible, reload } = await fixture();
  onTestFinished(() => rmSync(root, { recursive: true, force: true }));
  const a = stage("one", "alpha");
  const b = stage("two", "bravo");
  const first = claim(a);
  const also = claim(a);
  const second = claim(b);
  const empty = claim(null);
  await ready();
  expect(first.report).toHaveBeenCalledWith("ready");
  expect(also.report).toHaveBeenCalledWith("ready");
  expect(second.report).toHaveBeenCalledWith("conflict");
  expect(empty.report).toHaveBeenCalledWith("conflict");
  first.release();
  await ready();
  expect(visible.map((skill) => skill.content)).toEqual(["alpha"]);
  expect(reload).toHaveBeenCalledOnce();
  also.release();
  await ready();
  expect(visible).toEqual([]);
  expect(second.report).toHaveBeenCalledOnce();
  const next = claim(b);
  await ready();
  expect(next.report).toHaveBeenCalledWith("ready");
  expect(visible.map((skill) => skill.content)).toEqual(["bravo"]);
});

it("admits matching bytes and switches asset paths when the original panel closes", async () => {
  const { root, stage, claim, ready, visible } = await fixture();
  onTestFinished(() => rmSync(root, { recursive: true, force: true }));
  const a = stage("one", "alpha");
  const b = stage("two", "alpha");
  writeFileSync(join(a, ".keepdeck-fingerprint"), "stale");
  const first = claim(a);
  const second = claim(b);
  await ready();
  expect(second.report).toHaveBeenCalledWith("ready");
  expect(visible[0].path).toBe(join(a, "test", "SKILL.md"));
  first.release();
  await ready();
  expect(visible[0].path).toBe(join(b, "test", "SKILL.md"));
  renameSync(b, join(root, "retired"));
  stage("two", "updated");
  await ready();
  expect(visible[0].content).toBe("updated");
  rmSync(b, { recursive: true });
  await ready();
  expect(visible).toEqual([]);
  expect(second.report).toHaveBeenLastCalledWith("invalid");
});

it.each(["bytes", "execute", "nested link", "new directory", "manifest"] as const)(
  "rechecks %s and keeps the unchanged peer even after the first view changes", async (change) => {
    const { root, stage, claim, ready, visible } = await fixture();
    onTestFinished(() => rmSync(root, { recursive: true, force: true }));
    const a = stage("one", "alpha");
    const b = stage("two", "alpha");
    for (const dir of [a, b]) writeFileSync(join(dir, ".keepdeck-fingerprint"), "same but stale");
    const one = claim(a);
    const two = claim(b);
    await ready();
    expect(one.report).toHaveBeenCalledWith("ready");
    expect(two.report).toHaveBeenCalledWith("ready");
    const asset = join(a, "test", "files", "asset");
    switch (change) {
      case "bytes": writeFileSync(asset, "two"); break;
      case "execute": chmodSync(asset, 0o700); break;
      case "nested link": symlinkSync(b, join(a, "test", "files", "linked")); break;
      case "new directory": mkdirSync(join(a, "test", "new")); break;
      case "manifest": stage("one", "gamma"); break;
    }
    await ready();
    expect(one.report).toHaveBeenLastCalledWith(change === "nested link" ? "invalid" : "conflict");
    expect(two.report).toHaveBeenCalledOnce();
    expect(visible[0]).toMatchObject({ content: "alpha", path: join(b, "test", "SKILL.md") });
    const retry = claim(a);
    await ready();
    expect(retry.report).not.toHaveBeenCalledWith("ready");
  },
);

it("pins absence of skills and refuses missing or unreadable staged views", async () => {
  const { root, stage, claim, ready, visible } = await fixture();
  onTestFinished(() => rmSync(root, { recursive: true, force: true }));
  const first = claim(null);
  const hidden = claim(stage("one", "alpha"));
  const missing = claim(join(root, "missing"));
  await ready();
  expect(first.report).toHaveBeenCalledWith("ready");
  expect(hidden.report).toHaveBeenCalledWith("conflict");
  expect(missing.report).toHaveBeenCalledWith("invalid");
  expect(visible).toEqual([]);
});

it("refuses skills on a server with no registry without blocking unconfigured panels", async () => {
  const { root, stage } = await fixture();
  onTestFinished(() => rmSync(root, { recursive: true, force: true }));
  const registry = await locationSkills(undefined);
  const staged = vi.fn();
  const plain = vi.fn();
  registry.claim(stage("one", "alpha"), staged);
  registry.claim(null, plain);
  await registry.ready();
  expect(staged).toHaveBeenCalledWith("invalid");
  expect(plain).toHaveBeenCalledWith("ready");
  expect(registry.hasSkills()).toBe(false);
});

it("does not grant access on a failed registry reload and allows a fresh attempt", async () => {
  const { root, stage, claim, ready, reload } = await fixture();
  onTestFinished(() => rmSync(root, { recursive: true, force: true }));
  const dir = stage("one", "alpha");
  reload.mockRejectedValueOnce(new Error("could not reload"));
  const first = claim(dir);
  await expect(ready()).rejects.toThrow("could not reload");
  expect(first.report).toHaveBeenCalledWith("invalid");
  const second = claim(dir);
  await ready();
  expect(second.report).toHaveBeenCalledWith("ready");
  expect(first.report).toHaveBeenCalledOnce();
});
