import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { TaskDetails } from "../../ipc/generated/tasks/TaskDetails";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import type { HeldBoard } from "./boardView";
import { glanceViewOf, startOf } from "./glanceView";
import { LAST_LIFE, heldAt } from "./published.test-support";
import { statusMark } from "./taskRowView";

const HOUR = 3_600_000;
const published = heldAt(LAST_LIFE.life, LAST_LIFE.version);
const like = present(published.snapshot.tasks.find((task) => task.head.id === "task-1"), "a task");
const task = (n: number, head: Partial<TaskView["head"]> = {}, facts: Partial<TaskView["facts"]> = {}): TaskView => ({
  head: { ...like.head, uid: `uid-${n}`, id: `task-${n}`, title: `Title ${n}`, status: "todo", assignee: null, labels: [], teamId: "team-1", moved: { ...like.head.moved, at: 0 }, ...head },
  facts: { ...like.facts, epic: null, epicTasks: null, openBlockers: [], ...facts },
});
const boardOf = (...tasks: TaskView[]): HeldBoard => ({ ...published.board, tasks: Object.fromEntries(tasks.map((one) => [one.head.uid, one])) });
const FROM = { open: { teamId: "team-1" }, teams: [{ id: "team-2", name: "web" }], now: 3 * HOUR };
const at = (board: HeldBoard, key: string, details: TaskDetails | null = null) => glanceViewOf(key, board, details, FROM);
const details = (body: string, ...comments: [string, string][]): TaskDetails => ({ uid: "uid-1", id: "task-1", body, bodyV: 1, comments: comments.map(([from, text], n) => ({ n: n + 1, at: n, from, body: text })), briefs: [], log: [], handIn: null });

describe("a linked task at a glance", () => {
  it("says at once what the page holds of it: where it stands, with whom, how long, and what it waits on", () => {
    const board = boardOf(task(1, { assignee: "impl-1", labels: ["ui"] }, { openBlockers: ["task-2", "task-3"], waitingParent: { id: "task-9", blockers: [] } }));
    expect(at(board, "task-1")).toEqual({
      id: "task-1",
      title: "Title 1",
      ring: statusMark("todo"),
      status: "To do",
      facts: "impl-1 · 3h",
      path: null,
      progress: null,
      holds: ["Waits on task-2, task-3", "Waits with task-9, which is Blocked"],
      labels: ["ui"],
      brief: null,
      comment: null,
    });
    expect(at(board, "task-9")).toBeNull();
  });

  it("names the team of another team's task, and nobody for one nobody has", () => {
    expect(at(boardOf(task(1, { teamId: "team-2" })), "task-1")?.facts).toBe("unassigned · 3h · web");
    // From the list, the heading it is glanced at by says the team.
    expect(glanceViewOf("task-1", boardOf(task(1, { teamId: "team-2" })), null, { ...FROM, open: null })?.facts).toBe("unassigned · 3h");
  });

  it("a closed task waits on nothing", () => {
    expect(at(boardOf(task(1, { status: "done" }, { openBlockers: ["task-2"] })), "task-1")?.holds).toEqual([]);
  });

  it("tells its parents topmost first, what is between the topmost and the nearest folded", () => {
    const under = (n: number) => task(n, {}, { epic: `task-${n - 1}` });
    const board = boardOf(task(1), under(2), under(3), under(4));
    expect([2, 3, 4].map((n) => at(board, `task-${n}`)?.path)).toEqual(["Title 1", "Title 1 › Title 2", "Title 1 › … › Title 3"]);
  });

  it("adds the start of its brief and the last word said of it, once they are read", () => {
    const board = boardOf(task(1));
    expect(at(board, "task-1", details("The brief.", ["lead", "First."], [published.board.facts.person, "Last."]))).toMatchObject({ brief: "The brief.", comment: { by: "you", text: "Last." } });
    expect(at(board, "task-1", details(" \n"))).toMatchObject({ brief: null, comment: null });
  });
});

describe("the start of a text", () => {
  it("is the whole of a short one, and is cut at a word where it is long", () => {
    expect(startOf(" Short.\n")).toBe("Short.");
    const long = `${"word ".repeat(59)}ending-here and-more`;
    // 295 letters, then a word that goes past the 300th.
    expect(startOf(long)).toBe(`${"word ".repeat(59).trimEnd()}…`);
    // A word that ends right at it stays.
    expect(startOf(`${"word ".repeat(59)}fives and more`)).toBe(`${"word ".repeat(59)}fives…`);
  });

  it("cuts a run with no space where it must, and a letter of two halves never between them", () => {
    expect(startOf("a".repeat(400))).toBe(`${"a".repeat(300)}…`);
    expect(startOf(`${"a".repeat(299)}😀${"b".repeat(50)}`)).toBe(`${"a".repeat(299)}…`);
  });

  it("takes no more than eight lines, however short", () => {
    const lines = Array.from({ length: 12 }, (_, n) => `- ${n}`);
    expect(startOf(lines.join("\n"))).toBe(`${lines.slice(0, 8).join("\n")}…`);
    expect(startOf(lines.slice(0, 8).join("\n"))).toBe(lines.slice(0, 8).join("\n"));
  });
});
