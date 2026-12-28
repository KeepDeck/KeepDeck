import { execFileSync } from "node:child_process";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { TOOLS_ENV } from "./tools.test-support.mjs";

/**
 * fast-import's `data` command: the exact byte count, then the bytes.
 * @param {string} text
 * @returns {[string, string]}
 */
const data = (text) => [`data ${Buffer.byteLength(text)}`, text];

/**
 * A throwaway repository holding `history`, checked out at main. ONE
 * `git fast-import` writes it all, one shell starts the three commands it
 * takes: built a git process per step, a case paid seconds of process spawns
 * before the script under test ran once.
 *
 * Each step lands on main by its first parent: a commit, or with
 * `merge: true` a merge of a one-commit side branch. Either carries its
 * change: the `files` it sets ({ path: text }), the symlinks it sets
 * ({ path: target }) and the paths it removes. `at` dates it, in unix
 * seconds; undated steps follow each other by a minute. The caller removes
 * the directory.
 *
 * A merge brings the change its side commit made, a second earlier when
 * dated. By design its tree lacks the one file only the side commit has, and
 * the `side` branch stays behind: the scripts read neither a merge's whole
 * tree nor the branch list. `nested` makes the side commit a merge too, of a
 * part of the work that had a branch of its own.
 *
 * @typedef {{ files?: Record<string, string>, links?: Record<string, string>, remove?: string[] }} GitChange
 * @typedef {GitChange & { subject: string, merge?: boolean, nested?: boolean, at?: number }} GitStep
 * @param {GitStep[]} history
 * @param {{parent: string, env: NodeJS.ProcessEnv}} [sandbox]
 * @returns {string} the repository's directory
 */
export function gitRepo(history, sandbox) {
  /** @type {string[]} */
  const stream = [];
  let mark = 0;
  /**
   * @param {string} ref
   * @param {string} subject
   * @param {GitChange} change
   * @param {number | undefined} at
   * @param {number | null} [from] the mark of the first parent, if any
   * @param {number | null} [merge] the mark of the merged side commit, if any
   * @returns {number} this commit's mark
   */
  const commit = (ref, subject, { files = {}, links = {}, remove = [] }, at, from, merge) => {
    mark += 1;
    stream.push(
      `commit ${ref}`,
      `mark :${mark}`,
      `committer test <test@example.com> ${at ?? 1_700_000_000 + mark * 60} +0000`,
      ...data(subject),
    );
    if (from) stream.push(`from :${from}`);
    if (merge) stream.push(`merge :${merge}`);
    for (const [path, text] of Object.entries(files)) {
      stream.push(`M 100644 inline ${path}`, ...data(text));
    }
    for (const [path, target] of Object.entries(links)) {
      stream.push(`M 120000 inline ${path}`, ...data(target));
    }
    for (const path of remove) stream.push(`D ${path}`);
    return mark;
  };

  /** @type {number | null} */
  let main = null;
  for (const { subject, merge = false, nested = false, at, ...change } of history) {
    const work = { ...change, files: { ...change.files, [`side-${mark}.txt`]: subject } };
    const before = at === undefined ? undefined : at - 1;
    const part = merge && nested ? commit("refs/heads/part", `part of: ${subject}`, {}, before, main) : null;
    const side = merge ? commit("refs/heads/side", `work for: ${subject}`, work, before, main, part) : null;
    main = commit("refs/heads/main", subject, change, at, main, side);
  }

  const dir = mkdtempSync(join(sandbox?.parent ?? tmpdir(), "kd-git-"));
  const build = "git init -q -b main --template= && git fast-import --quiet && git checkout -qf main";
  execFileSync("/bin/sh", ["-c", build], { cwd: dir, env: sandbox?.env ?? TOOLS_ENV, input: `${stream.join("\n")}\n` });
  return dir;
}
