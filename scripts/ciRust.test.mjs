import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { commandsFor, cratesFor, mayInvoke } from "./ci-rust.mjs";
import { gitRepo } from "./gitRepo.test-support.mjs";
import { TOOLS_ENV } from "./tools.test-support.mjs";

/** @type {import("./ci-rust.mjs").Crate[]} */
const CRATES = [
  { name: "keepdeck", dir: "src-tauri/", needs: ["keepdeck-roles", "keepdeck-usage", "keepdeck-vt", "serde"] },
  { name: "keepdeck-fsm", dir: "crates/keepdeck-fsm/", needs: [] },
  { name: "keepdeck-roles", dir: "crates/roles/impl/", needs: ["keepdeck-fsm"] },
  { name: "keepdeck-usage", dir: "crates/usage/impl/", needs: [] },
  { name: "keepdeck-vt", dir: "crates/keepdeck-vt/", needs: [] },
];

/** @type {string} */
let dir;
beforeAll(() => {
  dir = gitRepo([{
    subject: "files",
    files: {
      "crates/roles/impl/src/lib.rs": '#[ts(export, export_to = "roles/")]\nstruct Role;',
      "crates/usage/impl/src/prices.rs": 'include_str!("../../../../resources/prices.json");',
      "src-tauri/src/lib.rs": 'Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins/claude/conformance"); join("../src");',
      "plugins/codex/native/hooks.rs": 'include_str!("../src/protocol.json");',
      "src/ipc/roles.ts": 'invoke("roles_list");',
      "src/words.ts": "",
    },
  }]);
});
afterAll(() => rmSync(dir, { recursive: true, force: true }));

describe("the crates a change can break", () => {
  it.each([
    ["crates/keepdeck-vt/src/lib.rs", ["keepdeck", "keepdeck-vt"]],
    ["crates/keepdeck-vt/README.md", ["keepdeck", "keepdeck-vt"]],
    ["crates/keepdeck-fsm/src/lib.rs", ["keepdeck", "keepdeck-fsm", "keepdeck-roles"]],
    ["src-tauri/src/lib.rs", ["keepdeck"]],
    // Read by a crate that names it, or its folder.
    ["resources/prices.json", ["keepdeck", "keepdeck-usage"]],
    ["plugins/claude/conformance/killed.json", ["keepdeck"]],
    ["plugins/codex/src/protocol.json", ["keepdeck"]],
    ["src/ipc/generated/roles/Role.ts", ["keepdeck", "keepdeck-roles"]],
    // The page's own.
    ["src/words.ts", []],
    ["packages/plugin-api/src/context/usage.ts", []],
    ["pnpm-lock.yaml", []],
  ])("%s", (file, crates) => expect(cratesFor([file], dir, () => CRATES)).toEqual(crates));

  it.each(["Cargo.lock", "rust-toolchain.toml", ".cargo/config.toml", "crates/new/src/lib.rs", "resources/other.json", "src/ipc/generated/new/Type.ts", "scripts/ci-rust.mjs"])(
    "are all of them for %s", (file) => expect(cratesFor(["src-tauri/src/lib.rs", file], dir, () => CRATES)).toBeUndefined());

  it("are not even asked for when Rust reads nothing of the change", () => {
    expect(cratesFor(["src/words.ts", "README.md"], dir, () => { throw new Error("asked"); })).toEqual([]);
  });
});

it("checks the crates it is given, the app as the host harness, and the workspace when given none", () => {
  const all = [...commandsFor("test", undefined), ...commandsFor("clippy", undefined), ...commandsFor("bench", undefined)];
  expect(all.map((args) => args.join(" "))).toEqual([
    "test --locked --no-fail-fast --workspace",
    "clippy --locked --all-targets --workspace --exclude keepdeck -- -D warnings",
    "clippy --locked --all-targets -p keepdeck --features host-harness -- -D warnings",
    "bench --locked -p keepdeck-vt --bench vt -- --quick --noplot",
  ]);
  const some = ["keepdeck", "keepdeck-usage"];
  expect([...commandsFor("test", some), ...commandsFor("clippy", some), ...commandsFor("bench", some)].map((args) => args.join(" "))).toEqual([
    "test --locked --no-fail-fast -p keepdeck -p keepdeck-usage",
    "clippy --locked --all-targets -p keepdeck-usage -- -D warnings",
    "clippy --locked --all-targets -p keepdeck --features host-harness -- -D warnings",
  ]);
  // `cargo test` without a package would test the folder it stands in.
  expect(commandsFor("test", [])).toEqual([]);
  expect(commandsFor("clippy", ["keepdeck"])).toHaveLength(1);
});

it("asks for the test of the page's commands only for a file that may invoke one", () => {
  expect(mayInvoke(["src/ipc/roles.ts"], dir)).toBe(true);
  expect(mayInvoke(["src/words.ts", "src/gone.ts", "README.md"], dir)).toBe(false);
});

it("isolates Git configuration for Linux, Mac and host tests while retaining repository filters", () => {
  const home = mkdtempSync(join(tmpdir(), "kd-ci-git-"));
  try {
    const env = {
      HOME: home, PATH: home, TOOLS_PATH: TOOLS_ENV.PATH, MAC_CRATES: "keepdeck-git",
      GIT_CONFIG_SYSTEM: join(home, "system"), GIT_CONFIG_GLOBAL: join(home, ".gitconfig"),
      GIT_CONFIG_COUNT: "1", GIT_CONFIG_KEY_0: "filter.injected.clean", GIT_CONFIG_VALUE_0: "cat",
    };
    writeFileSync(env.GIT_CONFIG_SYSTEM, '[filter "lfs"]\nrequired = true\n');
    writeFileSync(env.GIT_CONFIG_GLOBAL, '[filter "global"]\nclean = cat\n');
    const git = { cwd: home, env: { ...env, PATH: TOOLS_ENV.PATH } };
    execFileSync("git", ["init", "-q", "--template=", "-b", "main"], git);
    execFileSync("git", ["config", "--local", "filter.local.clean", "cat"], git);

    // Only the two probes are on PATH. The scripts exercise their actual
    // spawn boundaries without launching Cargo or another test suite.
    for (const tool of ["cargo", "pnpm"]) {
      writeFileSync(join(home, tool), `#!/bin/sh
printf 'probe %s\\n' "$1"
PATH="$TOOLS_PATH" git config --name-only --get-regexp '^filter[.]'
`, { mode: 0o700 });
    }
    /** @param {string} script @param {...string} args */
    function probe(script, ...args) {
      const path = fileURLToPath(new URL(script, import.meta.url));
      const output = execFileSync(process.execPath, [path, ...args], { cwd: home, env, encoding: "utf8" });
      return output.split("\n").filter(line => /^(probe |filter\.)/.test(line));
    }
    const inherited = ["filter.lfs.required", "filter.global.clean", "filter.local.clean", "filter.injected.clean"];
    expect(probe("./ci-rust.mjs", "test")).toEqual(["probe test", "filter.local.clean"]);
    expect(probe("./ci-mac.mjs")).toEqual(["probe clippy", ...inherited, "probe test", "filter.local.clean"]);
    expect(probe("./ci-tests.mjs", "host")).toEqual(["probe exec", "filter.local.clean"]);
    expect(probe("./ci-rust.mjs", "build").slice(0, 5)).toEqual(["probe test", ...inherited]);
  } finally {
    rmSync(home, { recursive: true, force: true });
  }
});
