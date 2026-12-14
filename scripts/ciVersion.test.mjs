import { execFileSync, spawnSync } from "node:child_process";
import { afterEach, describe, expect, it } from "vitest";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { gitRepo } from "./gitRepo.test-support.mjs";
import { REPO } from "./lint/cliNames.mjs";

/** @type {string[]} */
const scratch = [];
afterEach(() => {
  for (const dir of scratch.splice(0)) rmSync(dir, { recursive: true, force: true });
});

function setup() {
  const sources = ["version-bump.mjs", "lib/entry.mjs"].map((file) => "scripts/" + file);
  const local = gitRepo([
    { subject: "initial", files: {
      "src-tauri/Cargo.toml": 'version = "1.0.0"\n',
      "package.json": '{"version":"1.0.0"}\n',
      "Cargo.lock": '[[package]]\nname = "keepdeck"\nversion = "1.0.0"\n',
      ...Object.fromEntries(sources.map((file) => [file, readFileSync(join(REPO, file), "utf8")])),
    } },
    { subject: "Merge: first (minor)", merge: true },
    { subject: "Merge: second", merge: true },
  ]);
  const remote = mkdtempSync(join(tmpdir(), "kd-origin-"));
  scratch.push(local, remote);
  /** @param {...string} args */
  const git = (...args) => execFileSync("git", args, { cwd: local, encoding: "utf8" }).trim();
  git("clone", "--bare", "-q", local, remote);
  git("remote", "add", "origin", remote);
  const sha = git("rev-parse", "HEAD");
  const output = join(local, ".git", "output");
  /** @param {string} id @param {...string} args */
  function run(id, ...args) {
    writeFileSync(output, "");
    const result = spawnSync("bash", [join(REPO, "scripts/ci-version.sh"), ...args], {
      cwd: local, encoding: "utf8", env: { ...process.env, GITHUB_SHA: sha, GITHUB_RUN_ID: id, GITHUB_OUTPUT: output },
    });
    return { status: result.status, stderr: result.stderr, output: readFileSync(output, "utf8") };
  }
  return { git, remote, sha, run };
}

describe("version queue", { timeout: 20000 }, () => {
  it("counts two pushes once and recovers the same manual request on re-run", () => {
    const { run, sha, git } = setup();
    const first = run("11");
    expect(first.status, first.stderr).toBe(0);
    expect(git("log", "-1", "--format=%s")).toBe("Bump version to 1.1.1");
    expect(first.output).toBe("sha=" + git("rev-parse", "HEAD") + "\nrelease=true\n");
    expect(run("12").output).toBe("sha=" + sha + "\nrelease=false\n");
    const manual = run("13", "--bump", "patch");
    expect(manual.status, manual.stderr).toBe(0);
    expect(git("log", "-1", "--format=%s")).toBe("Bump version to 1.1.2");
    expect(run("13", "--bump", "patch").output).toBe(manual.output);
    expect(run("11").output).toBe(first.output);
  });

  it("publishes no SHA or release intent after a refused push", () => {
    const { run, remote } = setup();
    writeFileSync(join(remote, "hooks/pre-receive"), "#!/bin/sh\nexit 1\n", { mode: 0o755 });
    const result = run("14");
    expect(result.stderr).toContain("Version push failed");
    expect(result.status).not.toBe(0);
    expect(result.output).toBe("");
  });
});
