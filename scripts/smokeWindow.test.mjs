import { spawnSync } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { REPO } from "./lint/cliNames.mjs";

/** Where the smoke builds, and the lock it holds from the build to the stop. */
const SMOKE = "/tmp/kdsmoke";
const LOCK = join(SMOKE, "lock");

/**
 * Stand-ins in `scratch` for every tool a build, a seed or a start would
 * call first — each notes in `ran` that it ran and fails, so nothing goes
 * further and nothing is made — and a run of the smoke on `worktree` with
 * them first on the PATH.
 *
 * @param {string} scratch
 */
function stubbed(scratch) {
  const bin = join(scratch, "bin");
  const ran = join(scratch, "ran");
  mkdirSync(bin);
  for (const tool of ["pnpm", "cargo", "cp", "mktemp", "mkdir"]) {
    const stub = join(bin, tool);
    writeFileSync(stub, `#!/bin/sh\necho "${tool} $*" >> "${ran}"\nexit 1\n`);
    chmodSync(stub, 0o755);
  }
  return {
    ran,
    smoke: (/** @type {string} */ worktree) => spawnSync(join(REPO, "scripts/smoke-window.sh"), [worktree], { env: { PATH: `${bin}:/usr/bin:/bin` }, encoding: "utf8" }),
  };
}

/**
 * The window's smoke (scripts/smoke-window.sh) builds KeepDeck from the
 * worktree it is given and starts it. What it refuses, it refuses before
 * anything is built, cloned or started — the only paths of the script a test
 * may run: the others build and launch the app.
 */
describe("smoke-window", () => {
  it("refuses a directory with no src-tauri/tauri.conf.json, building nothing", () => {
    const scratch = mkdtempSync(join(tmpdir(), "smoke-window-"));
    try {
      const { ran, smoke } = stubbed(scratch);
      const elsewhere = join(scratch, "not-a-worktree");
      mkdirSync(join(elsewhere, "src-tauri"), { recursive: true });
      const run = smoke(elsewhere);
      expect(run.stderr).toContain("no src-tauri/tauri.conf.json");
      expect(run.status).toBe(2);
      expect(existsSync(ran)).toBe(false);
    } finally {
      rmSync(scratch, { recursive: true, force: true });
    }
  });

  it("refuses to run beside another smoke, which holds the lock, building nothing and leaving its lock", (context) => {
    const scratch = mkdtempSync(join(tmpdir(), "smoke-window-"));
    const madeSmoke = !existsSync(SMOKE);
    mkdirSync(SMOKE, { recursive: true });
    try {
      // This test stands for the smoke that runs: it holds the lock, by its
      // own PID, as that smoke would.
      writeFileSync(LOCK, `${process.pid}\n`, { flag: "wx" });
    } catch {
      // A real smoke runs now: the lock is its own, not this test's.
      rmSync(scratch, { recursive: true, force: true });
      context.skip();
    }
    try {
      const { ran, smoke } = stubbed(scratch);
      const worktree = join(scratch, "worktree");
      mkdirSync(join(worktree, "src-tauri"), { recursive: true });
      writeFileSync(join(worktree, "src-tauri/tauri.conf.json"), "{}\n");
      const run = smoke(worktree);
      expect(run.stderr).toContain(`another smoke runs (pid ${process.pid})`);
      expect(run.status).toBe(4);
      expect(existsSync(ran)).toBe(false);
      expect(readFileSync(LOCK, "utf8")).toBe(`${process.pid}\n`);
    } finally {
      rmSync(LOCK, { force: true });
      try {
        if (madeSmoke) rmdirSync(SMOKE);
      } catch {
        // A smoke that started since keeps its directory.
      }
      rmSync(scratch, { recursive: true, force: true });
    }
  });
});
