// Which of the page's tests a pull request can break, from what each test
// imports, and the run of them. Everything but a pull request runs them all:
// the merge queue does, before main, so a test missed here is caught there.
//
//   node scripts/ci-tests.mjs plan        host=true|false, for the job's steps
//   node scripts/ci-tests.mjs unit|host   runs the tests of that suite
import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, globSync, readFileSync } from "node:fs";
import { dirname, extname, join } from "node:path";
import { build } from "esbuild";
import { changesOf, covers, levelOf } from "./ci-changes.mjs";
import { isEntryPoint } from "./lib/entry.mjs";
import { gitTestEnv } from "./lib/git-test-env.mjs";

/** @typedef {"unit" | "host"} Suite */
/** The tests to run, or why all of them. @typedef {{ tests: string[] } | { all: string }} Selection */

/** @type {Record<Suite, string>} */
export const CONFIGS = { unit: "vite.config.ts", host: "vitest.host.config.ts" };

/** What decides how every test runs, and this analysis itself. */
const EVERY_TEST = /(^|\/)(package\.json|tsconfig[^/]*\.json)$|^pnpm-(lock|workspace)\.yaml$|^\.npmrc$|^scripts\/(happy-dom\/|ci-(changes|mac|tests)\.mjs$)|^\.github\/actions\/setup\//;

/** With one of these a test reaches files it does not import. */
const DISK = /^(node:)?(fs(\/promises)?|child_process)$|^(esbuild|eslint|typescript|vite)$/;

/**
 * The files that match and are there, new ones too, without what git ignores.
 * @param {string} dir @param {readonly string[]} patterns
 */
function filesOf(dir, patterns) {
  return execFileSync("git", ["ls-files", "-z", "--cached", "--others", "--exclude-standard", ...patterns], { cwd: dir, encoding: "utf8", maxBuffer: 1 << 26 })
    .split("\0").filter((file) => file && existsSync(join(dir, file)));
}

/**
 * What each of `entries` imports, itself included, however far. A package
 * from node_modules is a name in `outside`.
 * @param {string} dir
 * @param {readonly string[]} entries
 */
async function importsOf(dir, entries) {
  // `import.meta.glob`, which only Vite knows, imports every file it matches.
  const globs = filesOf(dir, ["*.ts", "*.tsx"]).filter((file) => readFileSync(join(dir, file), "utf8").includes("import.meta.glob"));
  const { metafile } = await build({
    absWorkingDir: dir, bundle: true, write: false, metafile: true, outdir: "unused",
    stdin: { contents: entries.map((file) => `import ${JSON.stringify(`./${file}`)};`).join("\n"), resolveDir: dir, loader: "js" },
    platform: "node", format: "esm", logLevel: "silent", treeShaking: false, loader: { ".css": "empty" },
    plugins: [{
      name: "repository-only",
      setup({ onResolve, onLoad }) {
        // Vite's `./worker?worker`: the module it names, and what that imports.
        onResolve({ filter: /^\..*\?/ }, ({ path, resolveDir }) => ({ path: join(resolveDir, path.replace(/\?.*/, "")), namespace: "query" }));
        onLoad({ filter: /.*/, namespace: "query" }, ({ path }) =>
          ({ contents: `import ${JSON.stringify(path)}; export default {};`, resolveDir: dirname(path), loader: "js" }));
        if (globs.length > 0) {
          onLoad({ filter: new RegExp(`/(${globs.map((file) => file.replaceAll(".", "\\.")).join("|")})$`) }, ({ path }) => {
            const text = readFileSync(path, "utf8");
            const calls = [...text.matchAll(/import\.meta\.glob\(\s*"\/([^"]+)"/g)];
            // Written another way, it would import what nobody here sees.
            if (calls.length !== text.split("import.meta.glob").length - 1) throw new Error(`${path}: an import.meta.glob this does not read`);
            const matched = calls.flatMap(([, pattern]) => globSync(pattern, { cwd: dir }));
            const loader = extname(path) === ".tsx" ? "tsx" : "ts";
            return { contents: [text, ...matched.map((file) => `import ${JSON.stringify(join(dir, file))};`)].join("\n"), loader };
          });
        }
        onResolve({ filter: /^[^./]/ }, ({ path, kind }) =>
          kind === "entry-point" || path.startsWith("@keepdeck") ? undefined : { path, external: true });
      },
    }],
  });
  return new Map(entries.map((entry) => {
    /** @type {Set<string>} */
    const files = new Set();
    /** @type {Set<string>} */
    const outside = new Set();
    const pending = [entry];
    for (let file = pending.pop(); file !== undefined; file = pending.pop()) {
      if (files.has(file)) continue;
      files.add(file);
      for (const { path, external } of metafile.inputs[file]?.imports ?? []) {
        if (external) outside.add(path);
        else pending.push(path);
      }
    }
    return [entry, { files, outside }];
  }));
}

/**
 * A suite's test files, found by name each time: ciTests.test.mjs holds this
 * to what Vitest runs.
 * @param {Suite} suite @param {string} dir
 */
export function testFilesOf(suite, dir) {
  return filesOf(dir, ["*.test.ts", "*.test.tsx", "*.test.mjs"])
    .filter((file) => /\.host\.test\./.test(file) === (suite === "host"));
}

/**
 * The files a suite's config names: what runs before every test.
 * @param {string} dir @param {Suite} suite
 */
function setupOf(dir, suite) {
  const config = readFileSync(join(dir, CONFIGS[suite]), "utf8");
  return [...config.matchAll(/"(?:\.\/)?((?:src|scripts)\/[^"*]+\.(?:ts|mjs))"/g)].map(([, file]) => file);
}

/**
 * @param {Suite} suite
 * @param {readonly string[]} changed
 * @param {string} dir
 * @returns {Promise<Selection>}
 */
export async function testsFor(suite, changed, dir) {
  // The host suite runs on the app: Rust, and what the app is built from.
  const asked = suite === "host" ? changed.filter((file) => covers(levelOf(file), "native")) : changed;
  const every = asked.find((file) => file === CONFIGS[suite] || EVERY_TEST.test(file) || (suite === "host" && levelOf(file) === "rust"));
  if (every) return { all: `${every} changed` };
  if (asked.length === 0) return { tests: [] };

  const tests = testFilesOf(suite, dir);
  const setup = setupOf(dir, suite);
  const imports = await importsOf(dir, [...tests, ...setup]);
  /** @param {string} test @param {string} file */
  const loads = (test, file) => imports.get(test)?.files.has(file) ?? false;

  const prepared = asked.find((file) => setup.some((entry) => loads(entry, file)));
  if (prepared) return { all: `${prepared} changed, which runs before every test` };
  // A host test starts programs and hands over folders, which no import tells.
  const unseen = suite === "host" && asked.find((file) => !/\.tsx?$/.test(file) && !tests.some((test) => loads(test, file)));
  if (unseen) return { all: `${unseen} changed, which no test imports` };
  return {
    tests: tests.filter((test) => asked.some((file) => loads(test, file))
      || (suite === "unit" && [...imports.get(test)?.outside ?? []].some((name) => DISK.test(name)))),
  };
}

/** @param {Suite} suite @returns {Promise<Selection>} */
async function selected(suite) {
  const dir = process.cwd();
  const changed = changesOf(process.env.GITHUB_EVENT_NAME, dir);
  if (!changed) return { all: "not a pull request" };
  try {
    return await testsFor(suite, changed, dir);
  } catch (error) {
    // As with a broken import, which the type check names.
    console.error(error);
    return { all: "the imports are unknown" };
  }
}

if (isEntryPoint(import.meta.url)) {
  const [mode] = process.argv.slice(2);
  if (mode === "plan") {
    const selection = await selected("host");
    process.stdout.write(`host=${"all" in selection || selection.tests.length > 0}\n`);
  } else if (mode === "unit" || mode === "host") {
    const selection = await selected(mode);
    const files = "all" in selection ? [] : selection.tests;
    console.log("all" in selection ? `All ${mode} tests: ${selection.all}` : `${files.length} ${mode} test files:\n${files.join("\n")}`);
    if ("all" in selection || files.length > 0) {
      const env = mode === "host" ? gitTestEnv(process.env) : process.env;
      process.exitCode = spawnSync("pnpm", ["exec", "vitest", "run", "-c", CONFIGS[mode], ...files], { stdio: "inherit", env }).status ?? 1;
    }
  } else {
    console.error("usage: ci-tests.mjs plan|unit|host");
    process.exitCode = 2;
  }
}
