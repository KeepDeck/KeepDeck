import { spawnSync } from "node:child_process";
import { afterAll, afterEach, beforeAll, describe, expect, it } from "vitest";
import { cpSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { gitRepo } from "./gitRepo.test-support.mjs";
import { REPO } from "./lint/cliNames.mjs";
import { git, TOOLS_ENV } from "./tools.test-support.mjs";

/** A folder with the CI checkout in `local` and the repository it pushes to
 * in `origin`, which `local` names by a relative path: the folder can be
 * copied whole. */
function checkout() {
  const sources = ["version-bump.mjs", "lib/entry.mjs"].map((file) => "scripts/" + file);
  const dir = mkdtempSync(join(tmpdir(), "kd-version-"));
  renameSync(gitRepo([
    { subject: "initial", files: {
      "src-tauri/Cargo.toml": 'version = "1.0.0"\n',
      "package.json": '{"version":"1.0.0"}\n',
      "Cargo.lock": '[[package]]\nname = "keepdeck"\nversion = "1.0.0"\n',
      ...Object.fromEntries(sources.map((file) => [file, readFileSync(join(REPO, file), "utf8")])),
    } },
    { subject: "Merge: first (minor)", merge: true },
    { subject: "Merge: second", merge: true },
  ]), join(dir, "local"));
  git(dir, "clone", "--bare", "-q", "--template=", "local", "origin");
  git(join(dir, "local"), "remote", "add", "origin", "../origin");
  return dir;
}

/** The checkout's commit. @param {string} dir */
const head = (dir) => git(join(dir, "local"), "rev-parse", "HEAD");
/** The last commit's subject on the origin's main. @param {string} dir */
const subject = (dir) => git(join(dir, "origin"), "log", "-1", "--format=%s", "main");

// Real fetches and pushes, some fifteen processes a run: a loaded machine has
// taken several times their usual second or two.
const LIMIT = 20_000;

describe("version queue", { timeout: LIMIT }, () => {
  /** The queue after run 11 counted the push of `sha` and run 13 a manual
   * request; only copied from here on.
   * @type {string} */
  let done;
  /** @type {string} */
  let sha;
  /** What a run gave, and the commit it left on main.
   * @typedef {ReturnType<typeof run> & { head: string, subject: string }} Counted */
  /** @type {Counted} */
  let push;
  /** @type {Counted} */
  let manual;
  beforeAll(() => {
    done = checkout();
    sha = head(done);
    /** @param {string} id @param {...string} args */
    const count = (id, ...args) => ({ ...run(done, id, ...args), head: head(done), subject: subject(done) });
    push = count("11");
    manual = count("13", "--bump", "patch");
  }, LIMIT);
  afterAll(() => rmSync(done, { recursive: true, force: true }));

  /** @type {string[]} */
  const scratch = [];
  afterEach(() => {
    for (const dir of scratch.splice(0)) rmSync(dir, { recursive: true, force: true });
  });
  /** The queue as those two runs left it, the test's own. */
  function queue() {
    const dir = mkdtempSync(join(tmpdir(), "kd-version-"));
    scratch.push(dir);
    cpSync(done, dir, { recursive: true });
    return dir;
  }

  /** @param {string} dir @param {string} id @param {...string} args */
  function run(dir, id, ...args) {
    const output = join(dir, "output");
    writeFileSync(output, "");
    const result = spawnSync("bash", [join(REPO, "scripts/ci-version.sh"), ...args], {
      cwd: join(dir, "local"), encoding: "utf8",
      env: { ...TOOLS_ENV, GITHUB_SHA: sha, GITHUB_RUN_ID: id, GITHUB_OUTPUT: output },
    });
    return { status: result.status, stderr: result.stderr, output: readFileSync(output, "utf8") };
  }

  it("counts two merges in one commit, and a manual request in the next", () => {
    expect(push.status, push.stderr).toBe(0);
    expect(push.subject).toBe("Bump version to 1.1.1");
    expect(push.output).toBe("sha=" + push.head + "\nrelease=true\n");
    expect(manual.status, manual.stderr).toBe(0);
    expect(manual.subject).toBe("Bump version to 1.1.2");
    expect(manual.output).toBe("sha=" + manual.head + "\nrelease=true\n");
  });

  it("finds nothing left to count for the second push", () => {
    const dir = queue();
    expect(run(dir, "12").output).toBe("sha=" + sha + "\nrelease=false\n");
    expect(subject(dir)).toBe(manual.subject);
  });

  it("counts a manual request started again no second time, and gives what it gave", () => {
    const dir = queue();
    expect(run(dir, "13", "--bump", "patch").output).toBe(manual.output);
    expect(subject(dir)).toBe(manual.subject);
  });

  it("gives a push's run started again what it gave, whatever main has counted since", () => {
    expect(run(queue(), "11").output).toBe(push.output);
  });

  it("publishes no SHA or release intent after a refused push", () => {
    const dir = queue();
    // The system's own program: a hook written here would be new to macOS,
    // which spends a tenth of a second on a new executable's first run.
    mkdirSync(join(dir, "origin/hooks"));
    symlinkSync("/usr/bin/false", join(dir, "origin/hooks/pre-receive"));
    const result = run(dir, "14", "--bump", "patch");
    expect(result.stderr).toContain("Version push failed");
    expect(result.status).not.toBe(0);
    expect(result.output).toBe("");
  });
});
