import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { TASK_KEY_PREFIX } from "../../ipc/generated/tasks/ladder";
import { isTaskKey, KEY_PREFIX, keyIn, taskKeysIn } from "./taskKeys";

interface Case {
  name: string;
  text: string;
  keys: string[];
}

/** The cases the tasks crate keeps: what a text names is one answer, asked
 * here and there. */
function readCases(): Case[] {
  const parsed: unknown = JSON.parse(readFileSync(join(__dirname, "../../../crates/tasks/impl/src/domain/keys_in_text.json"), "utf8"));
  if (!Array.isArray(parsed)) throw new Error("keys_in_text.json holds no cases");
  return parsed.map((one: Case) => one);
}

describe("a task's key", () => {
  it("is the prefix Rust writes and a number, and nothing around it", () => {
    expect(KEY_PREFIX).toBe(TASK_KEY_PREFIX);
    expect(isTaskKey(`${TASK_KEY_PREFIX}1024`)).toBe(true);
    for (const other of ["", TASK_KEY_PREFIX, "task-x", "Task-1", "task-1 ", " task-1", "impl-1", "task--1", "task-1\n"]) {
      expect(isTaskKey(other), JSON.stringify(other)).toBe(false);
    }
  });

  it("is typed whole, whatever the case, or by its number alone", () => {
    expect(["task-12", " Task-12 ", "12"].map(keyIn)).toEqual(["task-12", "task-12", "task-12"]);
    expect(["", "task", "1.2", "x12", "task-12 and"].map(keyIn)).toEqual([null, null, null, null, null]);
  });

  it.each(readCases())("in a text: $name", ({ text, keys }) => {
    const found = taskKeysIn(text);
    expect(found.map((one) => one.key)).toEqual(keys);
    // Its place is where the text has it.
    expect(found.map((one) => text.slice(one.from, one.to))).toEqual(keys);
  });
});
