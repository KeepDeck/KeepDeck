import { execFileSync, spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { gitRepo } from "./gitRepo.test-support.mjs";
import { TOOLS_ENV } from "./tools.test-support.mjs";

/**
 * Two clones of a local remote. The main worktree has a partial index,
 * an incoming commit and a local commit. Its linked worktree is midway
 * through a conflicting merge. No inherited Git directory, config, hooks,
 * signing agent, credentials or network transport.
 *
 * The caller owns cleanup in finally, including on an assertion failure.
 * @param {number} [commits] first-parent history before the branches diverge
 */
export function gitClientFixture(commits = 10_000) {
  if (!Number.isSafeInteger(commits) || commits < 1) throw new RangeError("Expected at least one commit");
  const root = mkdtempSync(join(tmpdir(), "kd-client-"));
  const cleanup = () => rmSync(root, { force: true, recursive: true });
  const home = join(root, "home");
  const env = {
    PATH: TOOLS_ENV.PATH,
    HOME: home,
    XDG_CONFIG_HOME: home,
    TMPDIR: root,
    LC_ALL: "C",
    GIT_CONFIG_NOSYSTEM: "1",
    GIT_CONFIG_GLOBAL: "/dev/null",
    GIT_TERMINAL_PROMPT: "0",
    GIT_ALLOW_PROTOCOL: "file",
    GIT_TEMPLATE_DIR: "",
    GIT_AUTHOR_NAME: "Example",
    GIT_AUTHOR_EMAIL: "author@example.invalid",
    GIT_COMMITTER_NAME: "Example",
    GIT_COMMITTER_EMAIL: "author@example.invalid",
    GIT_AUTHOR_DATE: "2026-01-01T10:00:00Z",
    GIT_COMMITTER_DATE: "2026-01-01T10:00:00Z",
  };
  /** @param {string} cwd @param {...string} args */
  const git = (cwd, ...args) => execFileSync("git", args, { cwd, env, encoding: "utf8" }).trimEnd();
  /** @param {string} cwd @param {number} gap @param {number} limit */
  function search(cwd, gap, limit) {
    writeFileSync(join(cwd, "src/search.css"), `.search-results { gap: ${gap}px; }\n`);
    writeFileSync(join(cwd, "src/search.ts"), `export const limit = ${limit};\n`);
  }
  try {
    mkdirSync(home);
    const seed = gitRepo(Array.from({ length: commits }, (_, i) => ({
      subject: "Search revision " + i,
      merge: i > 0 && i % 100 === 0,
      files: {
        "src/search.css": ".search-results { gap: 12px; }\n",
        "src/search.ts": "export const limit = 20;\n",
        "revision.txt": String(i) + "\n",
      },
    })), { parent: root, env });
    const remote = join(root, "origin.git");
    const work = join(root, "project");
    const peer = join(root, "second clone");
    const conflict = join(root, "linked search");
    const detached = join(root, "detached");
    const empty = join(root, "empty");
    const sha256 = join(root, "sha256");
    git(root, "clone", "-q", "--bare", "--no-local", seed, remote);
    for (const dir of [work, peer]) git(root, "clone", "-q", remote, dir);
    git(work, "worktree", "add", "-q", "-b", "feature/search", conflict);
    git(work, "worktree", "add", "-q", "--detach", detached, "HEAD");
    search(conflict, 16, 40);
    git(conflict, "commit", "-qam", "Show more search results");
    search(work, 8, 10);
    git(work, "commit", "-qam", "Compact the results list");
    const merge = spawnSync("git", ["merge", "--no-edit", "main"], { cwd: conflict, env });
    if (merge.status !== 1 || git(conflict, "diff", "--name-only", "--diff-filter=U") !== "src/search.css\nsrc/search.ts") {
      throw merge.error ?? new Error("Expected conflicts in both search files");
    }
    writeFileSync(join(peer, "incoming.txt"), "incoming\n");
    git(peer, "add", "incoming.txt");
    git(peer, "commit", "-qm", "Add incoming change");
    git(peer, "push", "-q", "origin", "main");
    git(work, "fetch", "-q", "origin");
    search(work, 8, 30);
    git(work, "add", "src/search.ts");
    search(work, 8, 50);
    writeFileSync(join(work, "local notes.txt"), "untracked\n");
    git(root, "init", "-q", "-b", "main", empty);
    git(root, "init", "-q", "-b", "main", "--object-format=sha256", sha256);
    git(sha256, "commit", "-q", "--allow-empty", "-m", "Root");
    return { root, home, env, git, remote, work, peer, conflict, detached, empty, sha256, cleanup };
  } catch (error) {
    cleanup();
    throw error;
  }
}
