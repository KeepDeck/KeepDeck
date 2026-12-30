// Which jobs a pull request needs, from the files it changes. Everything but
// a pull request runs in full.
//
// A path no rule below names runs everything, so forgetting a rule costs
// time, never a missed check. A rule that promises too little is caught by
// ciChanges.test.mjs, which reads what Rust and the host suite really load.
import { execFileSync } from "node:child_process";
import { readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { MAC_CRATES, macCratesOf } from "./ci-mac.mjs";
import { isEntryPoint } from "./lib/entry.mjs";

/**
 * Each level includes the ones before it: `checks` is lint, types and unit
 * tests, `native` needs the frontend `web` builds, and every crate is part of
 * the host the suite in `native` runs on.
 * @typedef {"none" | "checks" | "web" | "native" | "rust"} Level
 */
/** @type {readonly Level[]} */
const LEVELS = ["none", "checks", "web", "native", "rust"];

/** The first rule that matches a path decides. @type {readonly [RegExp, Level][]} */
const RULES = [
  // Rust, and what it reads outside its crates.
  [/\.rs$/, "rust"],
  [/(^|\/)package\.json$/, "rust"],
  [/^(src|integration)\/.*\.json$/, "rust"],
  // The native route test embeds the declarations agents see.
  [/^src\/app\/mcp\/gitTools\.ts$/, "rust"],
  [/^src\/ipc\/generated\//, "rust"],
  [/^packages\/plugin-api\/(conformance|src\/context)\//, "rust"],
  [/^plugins\/claude\/conformance\//, "rust"],
  [/^plugins\/codex\/(native|resources|tests)\//, "rust"],
  [/^plugins\/codex\/src\/protocol\.json$/, "rust"],

  // Documents, their pictures and agent skills: no lint, type check or test
  // reads them.
  [/^(docs\/.*\.(md|png)|[^/]+\.md)$/, "none"],
  [/^(\.agents\/skills\/.*\.md|\.claude\/skills)$/, "none"],
  [/^(LICENSE|\.gitignore)$/, "none"],

  // Unit tests, and what only they load.
  [/^(src|packages|plugins|integration|scripts)\/.*(?<!\.host)\.test\.(ts|tsx|mjs)$/, "checks"],
  [/^scripts\/[^/]*\.test-support\.mjs$/, "checks"],

  // The pipeline: actionlint and its unit tests check it, and no build reads
  // it. A changed command of the `native` job first runs in the merge queue, or
  // on the branch when CI is started there by hand.
  [/^\.github\/workflows\//, "checks"],
  [/^scripts\/(ci-(lint-tools|release)|release-[^/]+|github-release-state)\.(mjs|sh)$/, "checks"],

  // In the frontend build, but not in the host suite: vitest loads
  // stylesheets empty, and no host test loads these packages.
  [/^(src|packages|plugins)\/.*\.css$/, "web"],
  [/^plugins\/(opencode|opencode-native|voice)\//, "web"],
  [/^packages\/plugin-guest\//, "web"],

  [/^(src|packages|plugins|integration)\//, "native"],
];

/** @param {string} file @returns {Level} */
export function levelOf(file) {
  return RULES.find(([pattern]) => pattern.test(file))?.[1] ?? "rust";
}

/** @param {readonly string[]} files @returns {Level} */
export function levelOfAll(files) {
  return LEVELS[Math.max(0, ...files.map((file) => LEVELS.indexOf(levelOf(file))))];
}

/**
 * Whether what `level` asks for includes `check`.
 * @param {Level} level @param {Level} check
 */
export function covers(level, check) {
  return LEVELS.indexOf(level) >= LEVELS.indexOf(check);
}

/**
 * The files a pull request changes: GitHub checks out its merge into the
 * base, whose first parent is the base. A renamed file counts at both paths.
 * @param {string} dir
 */
export function changedFiles(dir) {
  /** @param {string[]} args */
  const git = (...args) => execFileSync("git", args, { cwd: dir, encoding: "utf8" });
  git("rev-parse", "--verify", "--quiet", "HEAD^2");
  return git("diff", "--name-only", "--no-renames", "-z", "HEAD^1", "HEAD").split("\0").filter(Boolean);
}

/**
 * The files to judge a run by; undefined when it runs everything: it is not a
 * pull request, or its changes are unknown.
 * @param {string | undefined} event
 * @param {string} dir
 */
export function changesOf(event, dir) {
  if (event !== "pull_request") return undefined;
  try {
    return changedFiles(dir);
  } catch (error) {
    console.error("The changed files are unknown, so everything runs:", error);
    return undefined;
  }
}

/**
 * What a run needs, and the crates it checks on a Mac. Only a pull request
 * asks for that here: a release checks them all on the Mac that builds it.
 * @param {string | undefined} event
 * @param {string} dir
 * @returns {{ level: Level, mac: readonly string[] }}
 */
export function needsOf(event, dir) {
  const files = changesOf(event, dir);
  if (!files) return { level: "rust", mac: event === "pull_request" ? MAC_CRATES : [] };
  const level = levelOfAll(files);
  const why = files.filter((file) => levelOf(file) === level).slice(0, 10);
  console.error(`${files.length} changed files need "${level}", for one: ${why.join(", ")}`);
  /** @type {Set<string>} */
  const mac = new Set();
  for (const file of files) {
    const crates = macCratesOf(file, textOf(join(dir, file)));
    if (crates.length > 0) console.error(`${file} is checked on a Mac, in ${crates.join(", ")}`);
    for (const crate of crates) mac.add(crate);
  }
  return { level, mac: [...mac] };
}

/** @param {string} path */
function textOf(path) {
  // A removed file is not there, and a link may lead to a folder.
  return statSync(path, { throwIfNoEntry: false })?.isFile() ? readFileSync(path, "utf8") : "";
}

if (isEntryPoint(import.meta.url)) {
  const { level, mac } = needsOf(process.env.GITHUB_EVENT_NAME, process.cwd());
  // `rust` is no job: scripts/ci-rust.mjs asks for its crates.
  process.stdout.write(LEVELS.slice(1, -1).map((check) => `${check}=${covers(level, check)}\n`).join("") + `mac=${mac.join(" ") || "none"}\n`);
}
