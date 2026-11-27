import { readdirSync, readFileSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

/**
 * Who still reads the page's own copy of the task board's rules
 * (`src/domain/tasks`). The rules are the boards' machines' now, and the
 * page moves onto what they publish file by file. This list only
 * shrinks: a file that moved comes off it, and a new reader is refused.
 * Once the switch and its deletions are through, only the move from the
 * old board files reads the copy, since that move reads the old format.
 */
const REPO = join(dirname(fileURLToPath(import.meta.url)), "..");

const STILL_READING = [
  // The page's own board owner and its store glue, deleted at the switch.
  "src/app/tasks/dbBoardStore.ts",
  "src/app/tasks/storeDiff.ts",
  "src/app/tasks/tasksService.ts",
  "src/app/tasks/useBoardState.ts",
  "src/app/tasks/useTasksBoard.ts",
  // The move from the old board files, which stays the page's.
  "src/app/tasks/migration.ts",
  "src/app/tasks/storeWire.ts",
  "src/app/tasks/refusalText.ts",
  // The agents' commands, until they read the machines' answers.
  "src/app/tasks/taskCommands.ts",
  // The domain's own readers of the statuses (the settings' saved column
  // order) and of a task uid's form (the deck's saved references), which
  // may not read the wire: settled at the deletions.
  "src/domain/deck/persist.ts",
  "src/domain/settings/codecs.ts",
  "src/domain/settings/types.ts",
  // The views, until each reads the published views.
  "src/components/tasks/NewTaskForm.tsx",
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

/**
 * Whether `path` imports or re-exports anything of `src/domain/tasks`.
 * @param {string} path
 */
function readsTheCopy(path) {
  const text = readFileSync(join(REPO, path), "utf8");
  for (const [, specifier] of text.matchAll(/\bfrom\s+"([^"]+)"|\bimport\s+"([^"]+)"/g)) {
    if (!specifier?.startsWith(".")) continue;
    const target = relative(REPO, join(REPO, dirname(path), specifier));
    if (target === "src/domain/tasks" || target.startsWith("src/domain/tasks/")) return true;
  }
  return false;
}

describe("the page's own copy of the board's rules", () => {
  it("is read only by the files still listed, and by every one of them", () => {
    const readers = [...sources("src")].filter(readsTheCopy).sort();
    expect(readers).toEqual([...STILL_READING].sort());
  });
});
