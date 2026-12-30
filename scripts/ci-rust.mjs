// Which crates a pull request can break: the ones it changes, or whose tests
// read what it changes, and every crate that depends on those. Everything but
// a pull request checks them all: the merge queue does, before main.
//
//   node scripts/ci-rust.mjs plan               rust= and commands=true|false, for the job's steps
//   node scripts/ci-rust.mjs test|clippy|bench  runs it for those crates
//   node scripts/ci-rust.mjs build              builds what those need for every crate, for the cache
//   node scripts/ci-rust.mjs types DIRECTORY    compares the types their tests exported there
import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { dirname, join, normalize, relative } from "node:path";
import { changesOf, levelOf } from "./ci-changes.mjs";
import { isEntryPoint } from "./lib/entry.mjs";
import { gitTestEnv } from "./lib/git-test-env.mjs";
import { isRecord } from "./lib/guards.mjs";

/** @typedef {{ name: string, dir: string, needs: readonly string[] }} Crate */

const APP = "keepdeck";
const GENERATED = "src/ipc/generated/";

/** The frontend's code and build files. Rust reads none of them but the ones its sources name. */
const FRONTEND = /^(src(?!\/ipc\/generated\/)|packages|plugins|integration)\/.*\.tsx?$|(^|\/)package\.json$|^pnpm-(lock|workspace)\.yaml$|^(tsconfig[^/]*\.json|vite\.config\.ts|vitest\.host\.config\.ts|eslint\.config\.js)$|^scripts\/ci-tests\.mjs$/;

/**
 * The workspace's crates, as cargo tells them.
 * @param {string} dir
 * @returns {Crate[]}
 */
export function cratesOf(dir) {
  const { packages } = JSON.parse(execFileSync("cargo", ["metadata", "--locked", "--no-deps", "--format-version", "1"], {
    cwd: dir, encoding: "utf8", maxBuffer: 1 << 26, stdio: ["ignore", "pipe", "inherit"],
  }));
  if (!Array.isArray(packages)) throw new Error("cargo metadata names no packages");
  return packages.map((found) => {
    if (!isRecord(found) || typeof found.name !== "string" || typeof found.manifest_path !== "string" || !Array.isArray(found.dependencies)) {
      throw new Error("cargo metadata has another shape");
    }
    return {
      name: found.name,
      dir: `${relative(dir, dirname(found.manifest_path))}/`,
      needs: found.dependencies.flatMap((needed) => isRecord(needed) && typeof needed.name === "string" ? [needed.name] : []),
    };
  });
}

/**
 * The crate a file lies in.
 * @param {readonly Crate[]} crates @param {string} file
 */
function homeOf(crates, file) {
  return crates.filter(({ dir }) => file.startsWith(dir)).sort((a, b) => b.dir.length - a.dir.length)[0];
}

/**
 * What the crates' sources name outside their crate, by a path that starts
 * with `../`, and the crates that do. A folder stands for all it holds.
 * @param {string} dir
 * @param {readonly Crate[]} crates
 * @returns {Map<string, Set<string>>}
 */
export function namedOutside(dir, crates) {
  /** @type {Map<string, Set<string>>} */
  const named = new Map();
  /** @param {string} path @param {string} crate */
  const add = (path, crate) => named.set(path, (named.get(path) ?? new Set()).add(crate));
  const sources = execFileSync("git", ["ls-files", "-z", "*.rs"], { cwd: dir, encoding: "utf8", maxBuffer: 1 << 26 }).split("\0").filter(Boolean);
  for (const source of sources) {
    // The plugins' Rust lies in no crate: the app includes it by `#[path]`.
    const home = homeOf(crates, source) ?? crates.find(({ name }) => name === APP);
    if (!home || !existsSync(join(dir, source))) continue;
    const text = readFileSync(join(dir, source), "utf8");
    for (const [, path] of text.matchAll(/"((?:\.\.\/)+[^"\s{}]+)"/g)) {
      // include_str! starts at the source, CARGO_MANIFEST_DIR at the crate.
      for (const base of [dirname(source), home.dir]) {
        const file = normalize(join(base, path));
        if (!file.startsWith("..")) add(file, home.name);
      }
    }
    // The types it exports for the page.
    for (const [, group] of text.matchAll(/export_to = "([^"/]+\/)/g)) add(GENERATED + group.slice(0, -1), home.name);
  }
  // One test reads the page's own sources; `commands` asks for it.
  named.delete("src");
  return named;
}

/**
 * The crates to check, or undefined for all of them.
 * @param {readonly string[]} changed
 * @param {string} dir
 * @param {(dir: string) => Crate[]} [list] asked only when Rust is concerned
 * @returns {string[] | undefined}
 */
export function cratesFor(changed, dir, list = cratesOf) {
  const files = changed.filter((file) => levelOf(file) === "rust");
  if (files.length === 0) return [];
  const crates = list(dir);
  const named = namedOutside(dir, crates);
  /** @type {Set<string>} */
  const asked = new Set();
  for (const file of files) {
    const home = homeOf(crates, file);
    const readers = [...named].filter(([path]) => file === path || file.startsWith(`${path}/`)).flatMap(([, names]) => [...names]);
    if (home) asked.add(home.name);
    for (const name of readers) asked.add(name);
    if (!home && readers.length === 0 && !FRONTEND.test(file)) {
      console.error(`Every crate: ${file} changed, and no crate names it`);
      return undefined;
    }
  }
  // A set grows as it is walked: what depends on a crate found here comes too.
  for (const name of asked) {
    for (const crate of crates) if (crate.needs.includes(name)) asked.add(crate.name);
  }
  return [...asked].sort();
}

/**
 * The commands of cargo that check the crates, all of them when undefined.
 * @param {"test" | "clippy" | "bench"} mode
 * @param {readonly string[] | undefined} crates
 * @returns {string[][]}
 */
export function commandsFor(mode, crates) {
  const packages = crates?.flatMap((crate) => ["-p", crate]) ?? ["--workspace"];
  if (mode === "test") return packages.length > 0 ? [["test", "--locked", "--no-fail-fast", ...packages]] : [];
  if (mode === "bench") {
    return !crates || crates.includes("keepdeck-vt")
      ? [["bench", "--locked", "-p", "keepdeck-vt", "--bench", "vt", "--", "--quick", "--noplot"]] : [];
  }
  const tools = crates?.filter((crate) => crate !== APP).flatMap((crate) => ["-p", crate]) ?? ["--workspace", "--exclude", APP];
  const strict = ["--", "-D", "warnings"];
  return [
    ...(tools.length > 0 ? [["clippy", "--locked", "--all-targets", ...tools, ...strict]] : []),
    // The app only as the host harness: without a display to tell it
    // anything, as on Linux, the plain app holds code nothing calls.
    ...(!crates || crates.includes(APP) ? [["clippy", "--locked", "--all-targets", "-p", APP, "--features", "host-harness", ...strict]] : []),
  ];
}

/**
 * The commands that build what the checks of every crate need, and run none
 * of the tests.
 * @returns {string[][]}
 */
export function buildCommands() {
  const built = [...commandsFor("test", undefined), ...commandsFor("bench", undefined)];
  return [...built.map(([command, ...args]) => [command, "--no-run", ...args]), ...commandsFor("clippy", undefined)];
}

/**
 * Whether the page may invoke a command it did not before: the one Rust test
 * that reads the page's sources, each file on its own.
 * @param {readonly string[]} changed
 * @param {string} dir
 */
export function mayInvoke(changed, dir) {
  return changed.some((file) => /^src\/.*\.tsx?$/.test(file) && existsSync(join(dir, file))
    && readFileSync(join(dir, file), "utf8").includes("invoke"));
}

/** @param {string} program @param {readonly string[]} args @param {NodeJS.ProcessEnv} [env] */
function run(program, args, env = process.env) {
  console.log(`${program} ${args.join(" ")}`);
  return spawnSync(program, args, { stdio: "inherit", env }).status === 0;
}

if (isEntryPoint(import.meta.url)) {
  const [mode, exported] = process.argv.slice(2);
  const dir = process.cwd();
  const changed = changesOf(process.env.GITHUB_EVENT_NAME, dir);
  const crates = changed && cratesFor(changed, dir);
  if (mode === "plan") {
    console.error(crates ? `Crates to check: ${crates.join(", ") || "none"}` : "Crates to check: all");
    process.stdout.write(`rust=${crates?.length !== 0}\ncommands=${!changed || mayInvoke(changed, dir)}\n`);
  } else if (mode === "test" || mode === "clippy" || mode === "bench") {
    const env = mode === "test" ? gitTestEnv(process.env) : process.env;
    if (!commandsFor(mode, crates).every((args) => run("cargo", args, env))) process.exitCode = 1;
  } else if (mode === "build") {
    if (!buildCommands().every((args) => run("cargo", args))) process.exitCode = 1;
  } else if (mode === "types" && exported) {
    // Some crates export some of the types: only those are compared.
    if (!run("scripts/regen-task-store.sh", [crates ? "--check-exported" : "--check", exported])) process.exitCode = 1;
  } else {
    console.error("usage: ci-rust.mjs plan|test|clippy|bench|build|types DIRECTORY");
    process.exitCode = 2;
  }
}
