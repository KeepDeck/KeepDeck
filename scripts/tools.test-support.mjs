import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { delimiter, dirname, join } from "node:path";

const gitFolder = (process.env.PATH ?? "").split(delimiter).find((folder) => folder !== "" && existsSync(join(folder, "git")));

/**
 * The environment a test starts a real tool with: the caller's, its PATH cut
 * to the folders that hold node, git and the system's own tools.
 *
 * Node starts a program named without a path by trying each PATH folder in
 * turn, and on macOS each miss costs milliseconds: behind a developer's long
 * PATH one `git` cost ten times what git itself does. The scripts under test
 * inherit this PATH, so what they start by name is found as fast.
 */
export const TOOLS_ENV = {
  ...process.env,
  PATH: [...new Set([dirname(process.execPath), ...(gitFolder ? [gitFolder] : []), "/usr/bin", "/bin"])].join(delimiter),
};

/**
 * What git prints for `args`, run in `cwd`.
 * @param {string} cwd
 * @param {...string} args
 */
export const git = (cwd, ...args) => execFileSync("git", args, { cwd, encoding: "utf8", env: TOOLS_ENV }).trim();
