import { readdirSync, readFileSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

/**
 * Who still reads the page's own copy of the task board's rules
 * (`src/domain/tasks`). The rules are the boards' machines' now, and the
 * page moves onto what they publish file by file. This list only
 * shrinks: a file that moved comes off it, and a new reader is refused.
 * Once the switch and its deletions are through, nothing reads the copy,
 * and it goes. A production file reaching it through a test's support
 * module is the linter's to refuse: no production code loads test support
 * (eslint.config.js, `TEST_SUPPORT`).
 */
const REPO = join(dirname(fileURLToPath(import.meta.url)), "..");

const STILL_READING = [
  // The page's own board owner and its store glue: nothing in production
  // runs them since the switch, and they go at the deletions.
  "src/app/tasks/dbBoardStore.ts",
  "src/app/tasks/storeDiff.ts",
  "src/app/tasks/tasksService.ts",
  // The page's own owner's reading of the store, and its words for what
  // it could not read: deleted with the owner.
  "src/app/tasks/storeWire.ts",
  "src/app/tasks/refusalText.ts",
  // The agents' commands' reading of their arguments — a task's key, a
  // kind, a priority, a since mark: settled at the deletions.
  "src/app/tasks/taskCommands.ts",
  // The domain's own readers of the statuses (the settings' saved column
  // order) and of a task uid's form (the deck's saved references), which
  // may not read the wire: settled at the deletions.
  "src/domain/deck/persist.ts",
  "src/domain/settings/codecs.ts",
  "src/domain/settings/types.ts",
  // The views, until each reads the published views.
  "src/presentation/tasks/boardReadModels.ts",
  "src/presentation/tasks/boardSettings.ts",
  "src/presentation/tasks/composer.ts",
  "src/presentation/tasks/composerView.ts",
  "src/presentation/tasks/formDraft.ts",
  "src/presentation/tasks/listView.ts",
  "src/presentation/tasks/newTaskFormView.ts",
  "src/presentation/tasks/notificationWords.ts",
  "src/presentation/tasks/queryView.ts",
  "src/presentation/tasks/rowDrag.ts",
  "src/presentation/tasks/taskDetailView.ts",
  "src/presentation/tasks/taskRowView.ts",
  "src/presentation/tasks/teamCardTasksLine.ts",
  "src/presentation/tasks/words.ts",
  "src/presentation/teamCardView.ts",
];

/** A test or its support: free to build the legacy shapes it tests. */
const TEST_FILE = /\.test\.|\.test-support\.|[tT]estSupport\./;

/**
 * Every production TypeScript file under `dir`, outside the copy itself.
 * @param {string} dir
 * @returns {Generator<string>}
 */
function* sources(dir) {
  for (const entry of readdirSync(join(REPO, dir), { withFileTypes: true })) {
    const path = `${dir}/${entry.name}`;
    if (entry.isDirectory()) {
      if (path !== "src/domain/tasks") yield* sources(path);
    } else if (/\.tsx?$/.test(entry.name) && !TEST_FILE.test(entry.name)) {
      yield path;
    }
  }
}

/** Every module a source names: imported, re-exported, imported for its
 * effects, or loaded at run time. */
const SPECIFIER = /\bfrom\s+"([^"]+)"|\bimport\s+"([^"]+)"|\b(?:import|require)\s*\(\s*"([^"]+)"\s*\)/g;

/**
 * Whether `text`, the source of the file at `path`, imports, re-exports or
 * loads anything of `src/domain/tasks` — by a relative path, or one from the
 * repo's root.
 * @param {string} text
 * @param {string} path
 */
function namesTheCopy(text, path) {
  for (const [, ...forms] of text.matchAll(SPECIFIER)) {
    const specifier = forms.find((form) => form !== undefined) ?? "";
    const target = specifier.startsWith(".") ? relative(REPO, join(REPO, dirname(path), specifier)) : specifier;
    if (target === "src/domain/tasks" || target.startsWith("src/domain/tasks/")) return true;
  }
  return false;
}

/** @param {string} path */
const readsTheCopy = (path) => namesTheCopy(readFileSync(join(REPO, path), "utf8"), path);

describe("the page's own copy of the board's rules", () => {
  it("is read only by the files still listed, and by every one of them", () => {
    const readers = [...sources("src")].filter(readsTheCopy).sort();
    expect(readers).toEqual([...STILL_READING].sort());
  });

  it("is read by whatever form names it, and by none that names something else", () => {
    const at = "src/presentation/tasks/probe.ts";
    for (const form of [
      'import { isOpen } from "../../domain/tasks";',
      'import type { Task } from "../../domain/tasks/model";',
      'export { TASK_STATUSES } from "../../domain/tasks/model";',
      'export * from "../../domain/tasks";',
      'import "../../domain/tasks/model";',
      'const rules = await import("../../domain/tasks");',
      'const rules = require( "../../domain/tasks/model" );',
      'import { isOpen } from "src/domain/tasks";',
    ]) {
      expect([form, namesTheCopy(form, at)]).toEqual([form, true]);
    }
    for (const form of [
      'import { taskByKey } from "./boardView";',
      'import type { Task } from "../../ipc/generated/tasks/Task";',
      'import { tasksRead } from "../../ipc/tasks";',
      'const words = await import("./boardWords");',
      'import { isOpen } from "../../domain/tasksX";',
    ]) {
      expect([form, namesTheCopy(form, at)]).toEqual([form, false]);
    }
  });
});
