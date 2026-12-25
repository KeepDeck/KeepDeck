import { execFileSync } from "node:child_process";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { ESLint } from "eslint";
import { describe, expect, it } from "vitest";

/**
 * Where each of the linter's rules holds.
 *
 * eslint.config.js refuses casts that switch the type checker off, explicit
 * `any`, TypeScript suppression comments, a component reaching past app's
 * hooks, and a CLI named in the core; it holds plain JavaScript to the
 * recommended rules and its runtime's globals. `pnpm lint` holds the whole tree to
 * them, and `pnpm build` starts with it; these tests pin each rule to the
 * files it is for, on probes.
 *
 * The probes are linted without the type program: no rule they exercise
 * reads a type, and building that program cold costs seconds — on a busy
 * machine, far past a test's budget. The type-aware rules are pinned
 * through the config instead.
 */
const REPO = join(dirname(fileURLToPath(import.meta.url)), "..");

/** A probe path in each tree eslint.config.js lints as TypeScript — and in
 * each component block, which replaces no-restricted-syntax with a copy of
 * its own that must carry the cast bans along. */
const TYPESCRIPT_PROBES = [
  "src/lint-probe.ts",
  "packages/code-kit/src/lint-probe.ts",
  "plugins/opencode/src/lint-probe.ts",
  "integration/lint-probe.ts",
  "src/components/probe/LintProbe.tsx",
  "src/components/probe/LintProbe.test.tsx",
];

/** The rules that read types: the first holds everywhere, the others in
 * production code. */
const ASSERTION = "@typescript-eslint/no-unsafe-type-assertion";
const ANY_TAKEN = ["argument", "assignment", "return"].map((taken) => `@typescript-eslint/no-unsafe-${taken}`);

const eslint = new ESLint({
  cwd: REPO,
  overrideConfig: {
    languageOptions: { parserOptions: { projectService: false } },
    rules: Object.fromEntries([ASSERTION, ...ANY_TAKEN].map((rule) => [rule, "off"])),
  },
});

describe("the linter", () => {
  it("catches suppressed checks in resource JS, and explicit any and suppressions in TypeScript — the root build configs included", async () => {
    const [resource] = await eslint.lintText(
      "// @ts-check\n// @ts-ignore\nconst value = 1;\n",
      { filePath: join(REPO, "plugins/opencode/resources/keepdeck-plugin/lint-probe.js") },
    );
    expect(resource.messages.map((message) => message.ruleId)).toEqual([
      "@typescript-eslint/ban-ts-comment",
    ]);
    // A root config (vite.config.ts) is TypeScript outside the app's
    // tsconfig: it takes the rules that need no types all the same.
    for (const file of ["src/lint-probe.ts", "lint-probe.config.ts"]) {
      const [typescript] = await eslint.lintText(
        "const value: any = 1;\n// @ts-expect-error\nvalue();\n",
        { filePath: join(REPO, file) },
      );
      expect(typescript.messages.map((message) => message.ruleId), file).toEqual([
        "@typescript-eslint/no-explicit-any",
        "@typescript-eslint/ban-ts-comment",
      ]);
    }
  });

  it("turns the rules that read types on, with their type program: an unchecked cast in every TypeScript tree, an `any` taken for a type in production", async () => {
    // How the rules read a value is typescript-eslint's to test; ours is that
    // they are on, with the types they need, where they hold. Being the only
    // type-aware rules is what lets every probe here lint untyped.
    const typed = new ESLint({ cwd: REPO });
    const tests = ["integration/lint-probe.ts", "src/components/probe/LintProbe.test.tsx"];
    for (const file of TYPESCRIPT_PROBES) {
      const config = await typed.calculateConfigForFile(join(REPO, file));
      const typeAware = Object.entries(config.rules)
        .filter(([id, [severity]]) => {
          const at = id.lastIndexOf("/");
          const rule = at < 0 ? undefined : config.plugins[id.slice(0, at)]?.rules?.[id.slice(at + 1)];
          return severity > 0 && rule?.meta?.docs?.requiresTypeChecking === true;
        })
        .map(([id]) => id);
      expect([file, typeAware]).toEqual([file, tests.includes(file) ? [ASSERTION] : [ASSERTION, ...ANY_TAKEN]]);
      expect(config.languageOptions.parserOptions.projectService).toBe(true);
    }
  });

  it("refuses a type declared over JSON.parse, and takes `unknown`, in every TypeScript tree", async () => {
    const source = [
      'export const declared: { id: string } = JSON.parse("{}");',
      'export const { id }: { id: string } = JSON.parse("{}");',
      'export const arrow = (): string[] => JSON.parse("[]");',
      'export function returned(): string[] { return JSON.parse("[]"); }',
      'export const read: unknown = JSON.parse("{}");',
      'export const reads = (): unknown => JSON.parse("{}");',
      'export function gives(): unknown { return JSON.parse("{}"); }',
      'export const later = async (): Promise<unknown> => JSON.parse("{}");',
      "",
    ].join("\n");
    for (const file of TYPESCRIPT_PROBES) {
      const [result] = await eslint.lintText(source, { filePath: join(REPO, file) });
      expect([file, result.messages.map((message) => [message.line, message.ruleId])]).toEqual([
        file,
        [1, 2, 3, 4].map((line) => [line, "no-restricted-syntax"]),
      ]);
    }
  });

  it("refuses `!`, the casts that switch the checker off, and broken hooks, in every TypeScript tree", async () => {
    const source = [
      'import { useEffect, useState } from "react";',
      "declare const maybe: string | null;",
      "export const sure: string = maybe!;",
      "export const never = 1 as never;",
      "const raw: unknown = 1;",
      "export const forced = raw as unknown as string;",
      "export function useProbe(on: boolean, value: number) {",
      "  if (on) useState(0);",
      "  useEffect(() => console.log(value), []);",
      "}",
      "",
    ].join("\n");
    for (const file of TYPESCRIPT_PROBES) {
      const [result] = await eslint.lintText(source, { filePath: join(REPO, file) });
      expect([file, result.messages.map((message) => [message.line, message.ruleId])]).toEqual([
        file,
        [
          [3, "@typescript-eslint/no-non-null-assertion"],
          [4, "no-restricted-syntax"],
          [6, "no-restricted-syntax"],
          [8, "react-hooks/rules-of-hooks"],
          [9, "react-hooks/exhaustive-deps"],
        ],
      ]);
    }
  });

  it("keeps a component to app's hooks, runtime context and types, and its test to app/testing besides", async () => {
    const source = [
      'import { updateSettings } from "../../app/settingsManager";',
      'import type { PluginCrash } from "../../app/pluginHealth";',
      'import { useSettings } from "../../app/useSettings";',
      'import { useReadyTasksBoard } from "../../app/tasks/useBoardState";',
      'import { useRuntimePart } from "../../app/runtimeContext";',
      'import { createUsageManager } from "../../app/testing";',
      "export const parts = [updateSettings, useSettings, useReadyTasksBoard, useRuntimePart, createUsageManager];",
      "export type Crash = PluginCrash;",
      "",
    ].join("\n");
    const [view] = await eslint.lintText(source, { filePath: join(REPO, "src/components/probe/LintProbe.tsx") });
    const [test] = await eslint.lintText(source, { filePath: join(REPO, "src/components/probe/LintProbe.test.tsx") });
    // app/testing is test support besides, which no production file loads.
    expect(view.messages.map((message) => [message.line, message.ruleId])).toEqual([
      [1, "@typescript-eslint/no-restricted-imports"],
      [6, "@typescript-eslint/no-restricted-imports"],
      [6, "no-restricted-syntax"],
    ]);
    // A view test has one door more — app/testing — and no other.
    expect(test.messages.map((message) => [message.line, message.ruleId])).toEqual([
      [1, "@typescript-eslint/no-restricted-imports"],
    ]);
  });

  it("keeps presentation inward and gives production components IPC through ports", async () => {
    const [presentation] = await eslint.lintText(
      'import type { DeckStore } from "../app/deckStore";\nimport "../components/DeckStage";\nimport "../ipc/app";\nimport "../plugins/git/src/status";\n',
      { filePath: join(REPO, "src/presentation/lint-probe.ts") },
    );
    const [component] = await eslint.lintText(
      'import "../../ipc/app";\nimport "../../plugins/git/src/status";\n',
      { filePath: join(REPO, "src/components/dock/lint-probe.ts") },
    );
    const [componentTest] = await eslint.lintText(
      'import "../../ipc/app";\n',
      { filePath: join(REPO, "src/components/dock/lint-probe.test.ts") },
    );
    expect(presentation.messages.map((message) => message.ruleId)).toEqual(
      Array(4).fill("no-restricted-imports"),
    );
    expect(component.messages.map((message) => message.ruleId)).toEqual(
      Array(2).fill("no-restricted-imports"),
    );
    expect(componentTest.messages).toEqual([]);
  });

  it("opens presentation and components to the generated wire's types, and to nothing else of IPC", async () => {
    const source = [
      'import type { TaskView } from "../../ipc/generated/tasks/TaskView";',
      'import { type TaskStatus } from "../../ipc/generated/tasks/TaskStatus";',
      'export type { Saving } from "../../ipc/generated/tasks/Saving";',
      'import { heard } from "../../ipc/generated/tasks/feedExamples";',
      'import { type TaskStatus as Status, TASK_STATUSES } from "../../ipc/generated/tasks/ladder";',
      'import "../../ipc/generated/tasks/Delta";',
      'export * from "../../ipc/generated/tasks/Notice";',
      'import type { Asked } from "../../ipc/tasks";',
      'import type { Thing } from "../../ipc/generatedX/thing";',
      'import type { BoardFeed } from "../../app/tasks/boardFeed";',
      "",
    ].join("\n");
    /** @param {import("eslint").Linter.LintMessage[]} messages */
    const lines = (messages) => messages.map((message) => [message.line, message.ruleId]);
    const [presentation] = await eslint.lintText(source, { filePath: join(REPO, "src/presentation/tasks/lint-probe.ts") });
    const [presentationTest] = await eslint.lintText(source, { filePath: join(REPO, "src/presentation/tasks/lint-probe.test.ts") });
    const [component] = await eslint.lintText(source, { filePath: join(REPO, "src/components/probe/LintProbe.tsx") });
    const wire = [4, 5, 6, 7].map((line) => [line, "@typescript-eslint/no-restricted-imports"]);
    expect(lines(presentation.messages)).toEqual([...wire, [8, "no-restricted-imports"], [9, "no-restricted-imports"], [10, "no-restricted-imports"]]);
    // A presentation test may take the values Rust writes there — to be
    // tested on what it publishes — and still nothing else of IPC or app.
    expect(lines(presentationTest.messages)).toEqual([[8, "no-restricted-imports"], [9, "no-restricted-imports"], [10, "no-restricted-imports"]]);
    // A component takes app's types freely, as before.
    expect(lines(component.messages)).toEqual([...wire, [8, "no-restricted-imports"], [9, "no-restricted-imports"]]);
  });

  it("keeps the domain framework-free, depending on nothing outside it", async () => {
    const [domain] = await eslint.lintText(
      [
        'import "react";',
        'import "@tauri-apps/api/core";',
        'import "../app/deckStore";',
        'import "../presentation/deckView";',
        'import "../../plugins/git/src/status";',
        'import "../../integration/harness";',
        "",
      ].join("\n"),
      { filePath: join(REPO, "src/domain/lint-probe.ts") },
    );
    expect(domain.messages.map((message) => [message.line, message.ruleId])).toEqual(
      [1, 2, 3, 4, 5, 6].map((line) => [line, "no-restricted-imports"]),
    );
  });

  it("keeps integration/ a leaf: the one place the host meets a real plugin, imported by none of src, packages or plugins", async () => {
    for (const file of ["src/lint-probe.ts", "packages/code-kit/src/lint-probe.ts", "plugins/opencode/src/lint-probe.ts"]) {
      const [leaf] = await eslint.lintText('import "../../integration/harness";\n', { filePath: join(REPO, file) });
      expect([file, leaf.messages.map((message) => message.ruleId)]).toEqual([file, ["no-restricted-imports"]]);
    }
    const [meeting] = await eslint.lintText(
      'import "../plugins/git/src/status";\nimport "../src/app/deckStore";\n',
      { filePath: join(REPO, "integration/lint-probe.ts") },
    );
    expect(meeting.messages).toEqual([]);
  });

  it("checks every plugin resource JS with @ts-check", () => {
    /** @type {string[]} */
    const files = [];
    /** @param {string} dir */
    const walk = (dir) => {
      for (const entry of readdirSync(dir, { withFileTypes: true })) {
        const path = join(dir, entry.name);
        const relative = path.slice(REPO.length + 1);
        if (entry.isDirectory()) walk(path);
        else if (entry.name.endsWith(".js") && /^plugins\/[^/]+\/resources\//.test(relative)) {
          files.push(path);
        }
      }
    };
    walk(join(REPO, "plugins"));
    // A run that read nothing proves nothing.
    expect(files.length).toBeGreaterThan(20);
    const missing = files
      .filter((file) => !readFileSync(file, "utf8").split("\n").slice(0, 6).some((line) => line.trim() === "// @ts-check"))
      .map((file) => file.slice(REPO.length + 1));
    expect(missing).toEqual([]);
  });

  it("holds each tree's run-time loads to the doors of its imports, and production code to no test support", async () => {
    /** The lines `no-restricted-syntax` refuses in `source` at `file`.
     * @param {string} source
     * @param {string} file */
    const refused = async (source, file) => {
      const [result] = await eslint.lintText(source, { filePath: join(REPO, file) });
      return result.messages.filter((message) => message.ruleId === "no-restricted-syntax").map((message) => message.line);
    };
    const presentation = [
      'export const wire = async () => await import("../../ipc/generated/tasks/ladder");',
      'export const required = () => require("../../ipc/generated/tasks/ladder");',
      'export const wiring = async () => await import("../../app/tasks/boardFeed");',
      'import { publishedFacts } from "./published.test-support";',
      'export { heldAt } from "./published.test-support";',
      'export * from "../../testing/values.test-support";',
      'export const later = async () => await import("./published.test-support");',
      'import { teamActsIn } from "../../domain/deck/reducer.testSupport";',
      "export const used = [publishedFacts, teamActsIn];",
      "",
    ].join("\n");
    expect(await refused(presentation, "src/presentation/tasks/lint-probe.ts")).toEqual([1, 2, 3, 4, 5, 6, 7, 8]);
    // A test takes the wire's values and its own support, never app.
    expect(await refused(presentation, "src/presentation/tasks/lint-probe.test.ts")).toEqual([3]);
    const domain = [
      'export const loads = async () => [await import("react"), await import("../app/deckStore")];',
      'export const tauri = () => require("@tauri-apps/api/core");',
      'import { teamActsIn } from "./deck/reducer.testSupport";',
      "export const used = teamActsIn;",
      "",
    ].join("\n");
    expect(await refused(domain, "src/domain/lint-probe.ts")).toEqual([1, 1, 2, 3]);
    expect(await refused(domain, "src/domain/lint-probe.test.ts")).toEqual([1, 1, 2]);
    const component = 'export const loads = async () => [await import("../../ipc/tasks"), await import("../../ipc/generated/tasks/ladder"), await import("./Probe.fake")];\n';
    expect(await refused(component, "src/components/probe/LintProbe.tsx")).toEqual([1, 1, 1]);
    // The app's own production code is held to it as well; app/testing,
    // which assembles the app for tests, is test support itself, and so is
    // a package's door for tests.
    const app = [
      'import { teamActsIn } from "../domain/deck/reducer.testSupport";',
      'import { createUsageManager } from "./testing";',
      'import { present } from "@keepdeck/plugin-api/testing";',
      'import { startDeck } from "../testing/host/deck";',
      'import { describe } from "vitest";',
      "export const used = [teamActsIn, createUsageManager, present, startDeck, describe];",
      "",
    ].join("\n");
    expect(await refused(app, "src/app/lint-probe.ts")).toEqual([1, 2, 3, 4, 5]);
    expect(await refused(app, "src/app/lint-probe.test.ts")).toEqual([]);
    expect(await refused(app, "src/app/testing.ts")).toEqual([]);
    // The host harness is test support itself.
    expect(await refused(app, "src/testing/host/lint-probe.ts")).toEqual([]);
  });

  it("holds a component test's run-time loads to its surface too", async () => {
    const source = [
      'import { vi } from "vitest";',
      'vi.mock("../../app/settingsManager", () => ({}));',
      'vi.mock("../../app/useSettings", () => ({}));',
      'export const load = async () => [await import("../../app/settingsManager"), await import("../../app/testing")];',
      "",
    ].join("\n");
    const [test] = await eslint.lintText(source, { filePath: join(REPO, "src/components/probe/LintProbe.test.tsx") });
    expect(test.messages.map((message) => [message.line, message.ruleId])).toEqual([
      [2, "no-restricted-syntax"],
      [4, "no-restricted-syntax"],
    ]);
    // A production component has no app/testing door, at run time either:
    // it is past app's surface, and test support besides.
    const [view] = await eslint.lintText(
      'export const load = async () => [await import("../../app/settingsManager"), await import("../../app/testing"), await import("../../app/useSettings")];\n',
      { filePath: join(REPO, "src/components/probe/LintProbe.tsx") },
    );
    const said = view.messages.filter((message) => message.ruleId === "no-restricted-syntax").map((message) => message.message);
    expect(said.sort()).toEqual([
      "A component loads app through its hooks or runtimeContext — at run time too.",
      "A component loads app through its hooks or runtimeContext — at run time too.",
      "Production code loads no test support: what a test builds stays in tests.",
    ]);
  });

  it("refuses a CLI named in the core, not in a plugin, a test or a comment", async () => {
    const leak = [
      "// codex in a comment decides nothing",
      'export const home = "CODEX_HOME";',
      "export const kimiDir = `${home}/.kimi-code`;",
      'export const encode = (codec: string) => "open code " + codec;',
      "export const tail = /\\.kimi-code\\//;",
      "",
    ].join("\n");
    /** @param {import("eslint").ESLint.LintResult} result */
    const rule = (result) => result.messages.filter((message) => message.ruleId === "keepdeck/no-cli-names");
    const [src] = await eslint.lintText(leak, { filePath: join(REPO, "src/lint-probe.ts") });
    expect(rule(src).map((message) => message.line)).toEqual([2, 3, 3, 5]);
    // The shared packages are core too.
    const [shared] = await eslint.lintText(leak, { filePath: join(REPO, "packages/code-kit/src/lint-probe.ts") });
    expect(rule(shared).map((message) => message.line)).toEqual([2, 3, 3, 5]);
    // A block that redefines no-restricted-syntax does not drop it.
    const [component] = await eslint.lintText(leak, { filePath: join(REPO, "src/components/dock/lint-probe.ts") });
    expect(rule(component)).toHaveLength(4);
    const [plugin] = await eslint.lintText(leak, { filePath: join(REPO, "plugins/opencode/src/lint-probe.ts") });
    const [test] = await eslint.lintText(leak, { filePath: join(REPO, "src/components/dock/lint-probe.test.ts") });
    expect([rule(plugin), rule(test)]).toEqual([[], []]);
  });

  it("holds an exempt file to its listed count and drops a stale exemption", async () => {
    // The deck migration is exempt for the one claude it names, for good.
    const filePath = join(REPO, "src/domain/migrations/migrations.ts");
    const source = readFileSync(filePath, "utf8");
    /** @param {string} text */
    const messages = async (text) =>
      (await eslint.lintText(text, { filePath }))[0].messages
        .filter((message) => message.ruleId === "keepdeck/no-cli-names")
        .map((message) => message.message);
    expect(await messages(source)).toEqual([]);
    expect(await messages(`${source}\nexport const more = "claude";\n`)).toEqual([
      expect.stringContaining("the new one belongs in the CLI's plugin"),
    ]);
    expect(await messages(`${source}\nexport const other = "codex";\n`)).toEqual([
      expect.stringContaining("not codex"),
      expect.stringContaining("the new one belongs in the CLI's plugin"),
    ]);
    expect(await messages("export const nothing = 1;\n")).toEqual([expect.stringContaining("delete its exemption")]);
  });

  it("holds every plain JavaScript file to the recommended rules and to the globals of the runtime it runs in", async () => {
    /** @param {string} file @param {string} text */
    const rules = async (file, text) =>
      (await eslint.lintText(text, { filePath: join(REPO, file) }))[0].messages.map((m) => m.ruleId);
    const NODE = "scripts/lint-probe.mjs";
    const BROWSER = "src/plugins/bridges/lint-probe.js";
    const NEUTRAL = "resources/reporters/lint-probe.js";
    // A runtime the file does not run in is an undefined name; the
    // reporters' wire runs in none it may name.
    expect(await rules(NODE, "process.exitCode = 0;\nwindow.x = 1;\n")).toEqual(["no-undef"]);
    expect(await rules(BROWSER, "window.x = 1;\nprocess.exitCode = 0;\n")).toEqual(["no-undef"]);
    expect(await rules("src-tauri/src/artifacts/refresh.js", "process.exitCode = 0;\n")).toEqual(["no-undef"]);
    expect(await rules(NEUTRAL, "window.x = 1;\nprocess.exitCode = 0;\n")).toEqual(["no-undef", "no-undef"]);
    expect(await rules(NEUTRAL, "export const seen = new Map(JSON.parse(\"[]\"));\n")).toEqual([]);
    for (const file of [NODE, "eslint.config.js", BROWSER, NEUTRAL]) {
      // Code built from text, and a name nobody reads — with the one idiom
      // that only looks unused: a key taken out to leave the rest.
      expect(
        await rules(
          file,
          "eval(\"1\");\nexport const f = new Function(\"return 1\");\nglobalThis.setTimeout(\"1\", 0);\n",
        ),
        file,
      ).toEqual(["no-eval", "no-new-func", "no-implied-eval"]);
      expect(await rules(file, "const unused = 1;\n"), file).toEqual(["no-unused-vars"]);
      expect(await rules(file, "const { a: _a, ...rest } = { a: 1, b: 2 };\nexport { rest };\n"), file).toEqual([]);
    }
  });

  it("puts every tracked JavaScript file under some rule — a new file or folder cannot slip past unlinted", async () => {
    const files = execFileSync("git", ["ls-files", "-z", "*.js", "*.mjs", "*.cjs"], { cwd: REPO, encoding: "utf8" })
      .split("\0")
      .filter(Boolean);
    expect(files.length).toBeGreaterThan(0);
    const unruled = [];
    for (const file of files) {
      const config = await eslint.calculateConfigForFile(join(REPO, file));
      const on = Object.values(config?.rules ?? {}).some((entry) => (Array.isArray(entry) ? entry[0] : entry) > 0);
      if (!on) unruled.push(file);
    }
    expect(unruled).toEqual([]);
  });
});
