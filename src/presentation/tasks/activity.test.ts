import { describe, expect, it } from "vitest";
import type { Change } from "../../ipc/generated/tasks/Change";
import type { LogChange } from "../../ipc/generated/tasks/LogChange";
import { activityLines, changeWords } from "./activity";
import { momentOf } from "./moment";

const NOW = 10_000_000;
const NAMES = { artifact: (slug: string) => (slug === "kd-plan" ? "The plan" : slug) };
const TASK = { author: "lead", created: 1_000 };
const entry = (at: number, change: Change, who = "lead"): LogChange => ({ at, by: { kind: "role", address: who }, change });
const linesOf = (log: LogChange[], task = TASK) => activityLines(task, log, NAMES, "user", NOW);
const renamed = (was: string): Change => ({ kind: "title", was, now: "x" });

describe("changeWords — a change as a sentence after its author", () => {
  it.each<[Change, string]>([
    [{ kind: "status", was: "in-progress", now: "review" }, "moved it to Review"],
    [{ kind: "assignee", was: null, now: "impl-1" }, "assigned it to impl-1"],
    [{ kind: "assignee", was: "impl-1", now: null }, "unassigned it"],
    [{ kind: "priority", was: "normal", now: "high" }, "set the priority to High"],
    [{ kind: "title", was: "Old", now: "New" }, "renamed it, was “Old”"],
    [{ kind: "labels", was: [], now: ["ui"] }, "added label ui"],
    [{ kind: "labels", was: ["bug"], now: [] }, "removed label bug"],
    [{ kind: "labels", was: ["bug", "a"], now: ["a", "ui", "docs"] }, "added labels ui, docs, removed label bug"],
    [{ kind: "labels", was: ["a", "b"], now: ["b", "a"] }, "reordered the labels"],
    [{ kind: "blockedBy", was: ["task-1"], now: ["task-1", "task-2"] }, "added blocker task-2"],
    [{ kind: "blockedBy", was: ["task-1", "task-2"], now: ["task-2", "task-1"] }, "reordered the blockers"],
    [{ kind: "artifacts", was: ["gone"], now: ["kd-plan"] }, "added artifact The plan, removed artifact gone"],
    [{ kind: "artifacts", was: ["a", "b"], now: ["b", "a"] }, "reordered the artifacts"],
    [{ kind: "body", versions: { was: 1, now: 2 } }, "edited the brief (v1 → v2)"],
    [{ kind: "body", versions: null }, "edited the brief (its earlier text was not kept)"],
    [{ kind: "parent", was: null, now: "task-6" }, "put under the epic task-6"],
    [{ kind: "parent", was: "task-6", now: null }, "taken out of the epic task-6"],
    [{ kind: "parent", was: "task-6", now: "task-9" }, "moved from the epic task-6 to task-9"],
    [{ kind: "copiedFrom", id: "task-1" }, "copied from task-1"],
    [{ kind: "copiedTo", id: "task-4" }, "copied to task-4"],
    [{ kind: "transferred", from: "api", to: "web" }, "moved from api to web"],
    [{ kind: "unread", field: "status", was: "todo", now: "paused" }, "changed the task"],
  ])("%j", (change, words) => {
    expect(changeWords(change, NAMES)).toBe(words);
  });
});

describe("activityLines — what was done to a task", () => {
  it("begins with who made it and when, and gives each entry one line", () => {
    const log = [entry(2_000, { kind: "assignee", was: null, now: "impl-1" }, "impl-1"), entry(2_000, { kind: "status", was: "todo", now: "in-progress" }, "impl-1")];
    // Started from the pool: two entries of one moment, two lines.
    expect(linesOf(log).map(({ who, text }) => `${who} ${text}`)).toEqual(["lead created the task", "impl-1 assigned it to impl-1", "impl-1 moved it to In progress"]);
    expect(linesOf([])).toEqual([{ kind: "change", key: "created", who: "lead", text: "created the task", at: momentOf(1_000, NOW) }]);
    expect(linesOf([], { ...TASK, author: "user" })[0].who).toBe("you");
  });

  it("says a copy's making once, and only when its log begins with it at that moment", () => {
    const from: Change = { kind: "copiedFrom", id: "task-5" };
    expect(linesOf([entry(1_000, from), entry(2_000, renamed("a"))]).map((line) => line.text)).toEqual(["created it as a copy of task-5", "renamed it, was “a”"]);
    expect(linesOf([entry(1_001, from)]).map((line) => line.text)).toEqual(["created the task", "copied from task-5"]);
  });

  it("keys each line by what it is, never its place: twins apart, and a log cut from the front keeps the rest", () => {
    const keys = (log: LogChange[]) => linesOf(log).map((line) => line.key);
    const log = [entry(2_000, renamed("a")), entry(2_000, renamed("b")), entry(3_000, renamed("c"))];
    expect(new Set(keys(log)).size).toBe(4);
    expect(keys(log.slice(2))[1]).toBe(keys(log)[3]);
  });
});
