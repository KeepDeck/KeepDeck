import { mkdirSync, rmSync, symlinkSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { createVitest } from "vitest/node";
import { CONFIGS, testFilesOf, testsFor } from "./ci-tests.mjs";
import { gitRepo } from "./gitRepo.test-support.mjs";

/** @type {string} */
let dir;
beforeAll(() => {
  dir = gitRepo([{
    subject: "files",
    files: {
      "vite.config.ts": 'setupFiles: ["src/setup.ts"], new URL("./scripts/hook.mjs", import.meta.url)',
      "vitest.host.config.ts": 'globalSetup: ["src/testing/host/build.ts"]',
      "scripts/hook.mjs": "",
      "src/setup.ts": 'import "./setupPart";',
      "src/setupPart.ts": "",
      "src/deck.ts": 'export * from "./pane";',
      "src/pane.ts": 'import type { Word } from "./words"; export const pane = 1;',
      "src/words.ts": "export type Word = string;",
      "src/highlight.ts": 'import Worker from "./worker?worker&inline"; Worker;',
      "src/worker.ts": 'import "./grammar";',
      "src/grammar.ts": "",
      "src/plugins.ts": 'export const found = import.meta.glob("/plugins/*/src/index.{ts,tsx}");',
      "src/styles.css": "",
      "src/alone.ts": "",
      "plugins/run/src/index.tsx": 'import "@keepdeck-plugins/common";',
      "plugins/common/package.json": '{ "name": "@keepdeck-plugins/common", "main": "index.ts" }',
      "plugins/common/index.ts": "",
      "src/testing/host/build.ts": "",
      "src/testing/host/stub.mjs": "",
      "src/deck.test.ts": 'import "./deck";',
      "src/lazy.test.ts": 'await import("./pane");',
      "src/highlight.test.ts": 'import "./highlight";',
      "src/plugins.test.ts": 'import "./plugins";',
      "src/sources.ts": 'import "node:fs";',
      "src/sources.test.ts": 'import "./sources";',
      "src/move.host.test.ts": 'import "node:fs"; import "./deck";',
      "src/quiet.host.test.ts": 'import "node:child_process";',
    },
  }]);
  mkdirSync(join(dir, "node_modules/@keepdeck-plugins"), { recursive: true });
  symlinkSync(join(dir, "plugins/common"), join(dir, "node_modules/@keepdeck-plugins/common"));
});
afterAll(() => rmSync(dir, { recursive: true, force: true }));

// It reads files no import names, so it runs whatever changes.
const reader = "src/sources.test.ts";

describe("the unit tests a change can break", () => {
  it.each([
    ["src/pane.ts", ["src/deck.test.ts", "src/lazy.test.ts"]],
    ["src/deck.test.ts", ["src/deck.test.ts"]],
    ["src/grammar.ts", ["src/highlight.test.ts"]],
    ["plugins/run/src/index.tsx", ["src/plugins.test.ts"]],
    ["plugins/common/index.ts", ["src/plugins.test.ts"]],
    ["src/words.ts", []],
    ["src/move.host.test.ts", []],
    ["crates/tasks/impl/src/lib.rs", []],
  ])("%s", async (file, tests) => {
    expect(await testsFor("unit", [file], dir)).toEqual({ tests: [...tests, reader].sort() });
  });

  it.each(["src/setupPart.ts", "scripts/hook.mjs", "vite.config.ts", "pnpm-lock.yaml", "plugins/run/package.json", "scripts/ci-tests.mjs", ".github/actions/setup/action.yml"])(
    "are all of them for %s", async (file) => expect(await testsFor("unit", [file], dir)).toHaveProperty("all"));
});

describe("the host tests a change can break", () => {
  it.each([
    [["src/pane.ts"], ["src/move.host.test.ts"]],
    [["src/quiet.host.test.ts"], ["src/quiet.host.test.ts"]],
    [["src/alone.ts"], []],
    [["src/deck.test.ts", "src/styles.css", "README.md"], []],
  ])("%s", async (files, tests) => expect(await testsFor("host", files, dir)).toEqual({ tests }));

  // The app itself, what starts it, and a program no test imports.
  it.each(["crates/tasks/impl/src/lib.rs", "src/testing/host/build.ts", "src/testing/host/stub.mjs", "vitest.host.config.ts"])(
    "are all of them for %s", async (file) => expect(await testsFor("host", [file], dir)).toHaveProperty("all"));
});

it.each(/** @type {const} */ (["unit", "host"]))("knows every file Vitest runs in the %s suite", async (suite) => {
  const root = fileURLToPath(new URL("..", import.meta.url));
  const vitest = await createVitest("test", { root, config: join(root, CONFIGS[suite]), watch: false });
  try {
    const runs = (await vitest.globTestSpecifications()).map(({ moduleId }) => relative(root, moduleId)).sort();
    expect(runs.length).toBeGreaterThan(50);
    expect(testFilesOf(suite, root).sort()).toEqual(runs);
  } finally {
    await vitest.close();
  }
});

it.each([
  ["an import that is not there", 'import "./gone";'],
  ["a glob it does not read", "import.meta.glob<unknown>(['/plugins/*.ts']);"],
])("fails on %s, for the caller to run everything", async (_, text) => {
  const broken = gitRepo([{ subject: "files", files: { "vite.config.ts": "", "src/a.test.ts": text } }]);
  try {
    await expect(testsFor("unit", ["src/a.test.ts"], broken)).rejects.toThrow();
  } finally {
    rmSync(broken, { recursive: true, force: true });
  }
});
