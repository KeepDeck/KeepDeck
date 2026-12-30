import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, renameSync, rmSync, statSync, symlinkSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { build } from "esbuild";
import ts from "typescript";
import { afterEach, describe, expect, it } from "vitest";
import { parse } from "yaml";
import { changedFiles, covers, levelOf, levelOfAll, needsOf } from "./ci-changes.mjs";
import { commandsFor, isMacCode, MAC_CODE, MAC_CRATES, macCratesOf } from "./ci-mac.mjs";
import { namedOutside } from "./ci-rust.mjs";
import { gitRepo } from "./gitRepo.test-support.mjs";
import { git, TOOLS_ENV } from "./tools.test-support.mjs";

const root = fileURLToPath(new URL("..", import.meta.url));
const tracked = git(root, "ls-files", "-z").split("\0").filter(Boolean);

/** @param {string} file */
const read = (file) => readFileSync(join(root, file), "utf8");

describe("what a changed file needs", () => {
  it.each([
    ["docs/agents/codex.md", "none"],
    ["README.md", "none"],
    ["docs/images/team.png", "none"],
    ["src/domain/deck.test.ts", "checks"],
    ["scripts/workflows.test.mjs", "checks"],
    ["src/styles/deck.css", "web"],
    ["plugins/git/src/index.tsx", "native"],
    ["src/app/deck.ts", "native"],
    ["src/testing/host/move.host.test.ts", "native"],
    ["plugins/run/src/manager.ts", "native"],
    ["plugins/not-written-yet/src/index.ts", "native"],
    ["src/ipc/generated/tasks/Task.ts", "rust"],
    ["crates/keepdeck-vt/README.md", "rust"],
    ["plugins/git/package.json", "rust"],
    ["pnpm-lock.yaml", "rust"],
    [".github/workflows/ci.yml", "checks"],
    ["scripts/ci-changes.mjs", "rust"],
    ["scripts/ci-release.mjs", "checks"],
    ["scripts/ci-mac.mjs", "rust"],
    ["scripts/ci-rust.mjs", "rust"],
    ["scripts/lib/git-test-env.mjs", "rust"],
    ["scripts/tools.test-support.mjs", "checks"],
    [".github/actions/setup/action.yml", "rust"],
    ["scripts/ci-archive.sh", "rust"],
    ["scripts/build-plugins.mjs", "rust"],
    ["a-new-folder/file", "rust"],
  ])("%s: %s", (file, level) => expect(levelOf(file)).toBe(level));

  it("takes the most any of the files needs, and nothing for no files", () => {
    expect(levelOfAll(["README.md", "src/styles/deck.css", "docs/agents/kimi.md"])).toBe("web");
    expect(levelOfAll(["src/styles/deck.css", "Cargo.lock", "README.md"])).toBe("rust");
    expect(levelOfAll([])).toBe("none");
  });
});

describe("what only a Mac can check", () => {
  const sources = tracked.filter((file) => /^(crates|src-tauri|plugins)\/.*\.rs$/.test(file));

  it.each([
    ["crates/terminal/impl/src/infrastructure/macos/display/mod.rs", "", ["keepdeck-terminal"]],
    ["crates/terminal/impl/src/infrastructure/paint/rows.rs", "", ["keepdeck-terminal"]],
    ["crates/terminal/impl/src/infrastructure/terminals.rs", "", []],
    ["crates/banners/impl/src/infrastructure/mod.rs", "", ["keepdeck-banners"]],
    ["crates/keepdeck-pty/src/peer.rs", '#[cfg(target_os = "macos")]', ["keepdeck", "keepdeck-pty-sessions"]],
    ["src-tauri/src/pointer.rs", "use objc2::class;", ["keepdeck"]],
    ["src-tauri/src/terminal_core/macos.rs", "", ["keepdeck"]],
    ["src-tauri/Cargo.toml", "", ["keepdeck"]],
    ["crates/lifecycle/impl/Cargo.toml", "", []],
    ["crates/lifecycle/impl/src/domain/mod.rs", "fn main() {}", []],
    ["src/app/deck.ts", 'target_os = "macos"', []],
    ["crates/keepdeck-purity/src/lib.rs", "objc2", []],
    // Code for macOS in a crate nobody listed, and what every crate is built with.
    ["crates/new/impl/src/lib.rs", '#[cfg(target_os = "macos")]', MAC_CRATES],
    ["Cargo.lock", "", MAC_CRATES],
    [".cargo/config.toml", "", MAC_CRATES],
    ["scripts/lib/git-test-env.mjs", "", MAC_CRATES],
  ])("%s", (file, text, crates) => expect(macCratesOf(file, text)).toEqual(crates));

  it("tests only the crates it is given, by the tests listed for them, and lints the app that calls them too", () => {
    expect(commandsFor(["keepdeck-banners"])).toEqual([
      ["clippy", "--locked", "--all-targets", "-p", "keepdeck-banners", "-p", "keepdeck", "--", "-D", "warnings"],
      ["test", "--locked", "--no-fail-fast", "-p", "keepdeck-banners", "--", "infrastructure::"],
    ]);
  });

  it("lists every crate with code for macOS, and every test beside it", () => {
    const missed = sources.filter((file) => isMacCode(file, read(file))).filter((file) => {
      const code = MAC_CODE.filter(({ home }) => file.startsWith(home));
      if (code.length === 0) return true;
      const inside = file.slice(code[0].home.length);
      const listed = code.flatMap(({ tests }) => tests);
      // The app's composition, whose own tests read sources; and the tests
      // of the crates' sources: Linux runs both.
      if (!/#\[(tokio::)?test/.test(read(file)) || inside === "src/lib.rs" || /^tests\/.*(pure|platform)\.rs$/.test(inside)) return false;
      const module = inside.replace(/^src\//, "").replace(/(\/mod)?\.rs$/, "").replaceAll("/", "::") + "::";
      if (listed.some((name) => module.startsWith(name))) return false;
      const own = [...read(file).matchAll(/#\[(?:tokio::)?test[^\]]*\](?:\s*#\[[^\]]*\])*\s*(?:async )?fn (\w+)/g)].map(([, name]) => name);
      return own.length === 0 || !own.every((name) => listed.includes(name));
    });
    expect(missed).toEqual([]);
  });

  it("names tests that are there: a filter that names none passes with nothing run", () => {
    const crates = Object.fromEntries(tracked.filter((file) => file.endsWith("/Cargo.toml"))
      .map((file) => [/^name = "(.*)"$/m.exec(read(file))?.[1], `${dirname(file)}/`]));
    for (const { crate, tests } of MAC_CODE) {
      const own = sources.filter((file) => file.startsWith(crates[crate]) && /#\[(tokio::)?test/.test(read(file)));
      for (const name of tests) {
        const path = `${crates[crate]}src/${name.replace(/::$/, "").replaceAll("::", "/")}`;
        const found = own.some((file) => file === `${path}.rs` || file.startsWith(`${path}/`) || read(file).includes(`fn ${name}(`));
        expect(found, `${crate}: ${name}`).toBe(true);
      }
    }
  });

  it("covers every module only macOS builds, named so by its parent", () => {
    const gated = sources.flatMap((file) => {
      const home = /\/(mod|lib|main)\.rs$/.test(file) ? dirname(file) : file.slice(0, -".rs".length);
      return [...read(file).matchAll(/#\[cfg\((?:all\(test, )?target_os = "macos"\)?\)\]\s+(?:pub(?:\([a-z]+\))? )?mod (\w+);/g)]
        .map(([, name]) => join(home, name));
    });
    expect(gated).toContain("src-tauri/src/quit_signal");
    const built = sources.filter((file) => gated.some((path) => file === `${path}.rs` || file.startsWith(`${path}/`)));
    expect(built.length).toBeGreaterThanOrEqual(gated.length);
    expect(built.filter((file) => !isMacCode(file, read(file)))).toEqual([]);
  });
});

describe("the rules against what the checks really load", () => {
  it("runs Rust for every file its sources name outside their crate", () => {
    const crates = tracked.filter((file) => file.endsWith("Cargo.toml") && dirname(file) !== ".")
      .map((file) => ({ name: /^name = "(.*)"$/m.exec(read(file))?.[1] ?? file, dir: `${dirname(file)}/`, needs: [] }));
    const named = [...namedOutside(root, crates).keys()].filter((path) => existsSync(join(root, path)));
    expect(named).toContain("resources/pricing/makers.json");
    expect(named).toContain("plugins/claude/conformance");
    const files = tracked.filter((file) => named.some((path) => file === path || file.startsWith(path + "/")));
    expect(files.filter((file) => levelOf(file) !== "rust")).toEqual([]);
  });

  it("runs the host suite for every file it imports or names", async () => {
    const suites = tracked.filter((file) => /\.host\.test\.tsx?$/.test(file));
    const { metafile } = await build({
      absWorkingDir: root, entryPoints: suites, bundle: true, write: false, metafile: true, outdir: "unused",
      // We only read the input graph. Emit shared imports once across all host suites.
      platform: "node", format: "esm", splitting: true, logLevel: "error", loader: { ".css": "empty" },
      plugins: [{
        name: "repository-only",
        setup({ onResolve, onLoad }) {
          onResolve({ filter: /^[^./]/ }, ({ path, kind }) =>
            kind === "entry-point" || path.startsWith("@keepdeck") ? undefined : { path, external: true });
          // Vite supplies the constructor. Keep the worker's own imports in the graph.
          onLoad({ filter: /\.ts$/ }, ({ path, suffix }) => suffix === "?worker&inline"
            ? { contents: readFileSync(path, "utf8") + "\nexport default Worker;", loader: "ts" }
            : undefined);
        },
      }],
    });
    const imported = Object.keys(metafile.inputs).map((file) => file.replace(/\?worker&inline$/, ""));
    expect(imported).toEqual(expect.arrayContaining(["plugins/codex/src/service.ts", "src/testing/host/host.ts"]));
    const named = imported.flatMap((file) => [...read(file).matchAll(/["'`]((?:plugins|packages|resources)\/[^"'`\s$]+)["'`]/g)])
      .map(([, path]) => path).filter((path) => existsSync(join(root, path)));
    expect(named).toContain("plugins/opencode-common/resources/keepdeck-plugin");
    const loaded = [...imported.filter((file) => !file.endsWith(".css")), ...named.map((path) =>
      statSync(join(root, path)).isDirectory() ? path + "/file" : path)];
    expect(loaded.filter((file) => !covers(levelOf(file), "native"))).toEqual([]);
  });
});

describe("the pipeline's own files", () => {
  it("runs the builds for every script their jobs, actions and package scripts run", () => {
    const { jobs } = parse(read(".github/workflows/ci.yml"));
    const actions = tracked.filter((file) => /^\.github\/actions\/.*\.yml$/.test(file)).map(read);
    const builds = [JSON.stringify([jobs.web, jobs.native]), ...actions, read("package.json")].join("\n");
    const pending = [...builds.matchAll(/scripts\/[\w./-]+\.(?:mjs|sh)/g)].map(([path]) => path);
    /** @type {Set<string>} */
    const run = new Set();
    for (let path = pending.pop(); path; path = pending.pop()) {
      if (run.has(path)) continue;
      run.add(path);
      const source = read(path);
      // Some scripts bundle virtual entry points with their own relative imports.
      if (/\.[cm]?js$/.test(path)) {
        const file = ts.createSourceFile(path, source, ts.ScriptTarget.Latest);
        for (const statement of file.statements) {
          if (!ts.isImportDeclaration(statement) && !ts.isExportDeclaration(statement)) continue;
          const name = statement.moduleSpecifier;
          if (name && ts.isStringLiteral(name) && /^\.\.?\//.test(name.text)) pending.push(join(dirname(path), name.text));
        }
      }
      for (const [, script] of source.matchAll(/"(scripts\/[\w./-]+\.(?:mjs|sh))"/g)) pending.push(script);
    }
    expect([...run]).toEqual(expect.arrayContaining([
      "scripts/ci-archive.sh", "scripts/regen-task-store.sh", "scripts/build-plugins.mjs", "scripts/lib/entry.mjs",
      "plugins/opencode-common/resources/keepdeck-plugin/deck-tools.js",
    ]));
    expect([...run].filter((file) => !covers(levelOf(file), "web"))).toEqual([]);
  });
});

describe("the changes of a pull request", () => {
  /** @type {string} */
  let dir;
  afterEach(() => rmSync(dir, { recursive: true, force: true }));

  /** A pull request's merge into main, as GitHub checks it out. @param {() => void} change */
  function merged(change) {
    dir = gitRepo([{ subject: "base" }]);
    // A runner has no identity to commit with.
    git(dir, "config", "user.name", "test");
    git(dir, "config", "user.email", "test@example.com");
    write("src/old.ts", "a file long enough for git to see that it was renamed\n");
    write("src/gone.ts", "gone\n");
    commit("files");
    git(dir, "checkout", "-q", "-b", "pull");
    change();
    commit("change");
    git(dir, "checkout", "-q", "main");
    // Main moves on: what it gained is not the pull request's change.
    write("Cargo.lock", "main\n");
    commit("main moves");
    git(dir, "merge", "-q", "--no-ff", "-m", "merge", "pull");
  }
  /** @param {string} file @param {string} text */
  function write(file, text) {
    mkdirSync(dirname(join(dir, file)), { recursive: true });
    writeFileSync(join(dir, file), text);
  }
  /** @param {string} subject */
  function commit(subject) {
    git(dir, "add", "-A");
    git(dir, "commit", "-q", "-m", subject);
  }
  /** @param {string} event */
  function outputs(event) {
    const script = fileURLToPath(new URL("./ci-changes.mjs", import.meta.url));
    const run = spawnSync(process.execPath, [script], {
      cwd: dir, encoding: "utf8", env: { ...TOOLS_ENV, GITHUB_EVENT_NAME: event },
    });
    expect(run.status).toBe(0);
    return run.stdout;
  }

  it("lists what the request changes: both paths of a rename, a removal, an odd name", () => {
    merged(() => {
      mkdirSync(join(dir, "docs"));
      renameSync(join(dir, "src/old.ts"), join(dir, "docs/new.md"));
      rmSync(join(dir, "src/gone.ts"));
      write('docs/a "quoted" имя.md', "text\n");
    });
    expect(changedFiles(dir).sort()).toEqual(['docs/a "quoted" имя.md', "docs/new.md", "src/gone.ts", "src/old.ts"]);
  });

  it("skips every job for documents and skills, and only for a pull request", () => {
    merged(() => {
      write("docs/note.md", "text\n");
      write(".agents/skills/review/SKILL.md", "text\n");
      mkdirSync(join(dir, ".claude"));
      symlinkSync("../.agents/skills", join(dir, ".claude/skills"));
    });
    expect(outputs("pull_request")).toBe("checks=false\nweb=false\nnative=false\nmac=none\n");
    for (const event of ["merge_group", "workflow_dispatch"]) {
      expect(outputs(event)).toBe("checks=true\nweb=true\nnative=true\nmac=none\n");
    }
  });

  it("asks for no Mac for the page's code", () => {
    merged(() => write("src/app/deck.ts", "text\n"));
    expect(outputs("pull_request")).toBe("checks=true\nweb=true\nnative=true\nmac=none\n");
  });

  it("asks for a Mac only when code for macOS changes, and only for its crate", () => {
    merged(() => write("src-tauri/src/menu.rs", "fn main() {}\n"));
    expect(outputs("pull_request")).toBe("checks=true\nweb=true\nnative=true\nmac=none\n");
    rmSync(dir, { recursive: true, force: true });
    merged(() => write("src-tauri/src/menu.rs", '#[cfg(target_os = "macos")]\nfn main() {}\n'));
    expect(outputs("pull_request")).toBe("checks=true\nweb=true\nnative=true\nmac=keepdeck\n");
  });

  it("runs everything when the checkout is not a pull request's merge", () => {
    dir = gitRepo([{ subject: "base" }]);
    expect(needsOf("pull_request", dir)).toEqual({ level: "rust", mac: MAC_CRATES });
  });
});
