import { describe, expect, it } from "vitest";
import type { Full } from "../../ipc/generated/tasks/Full";
import type { Hit } from "../../ipc/generated/tasks/Hit";
import type { Row } from "../../ipc/generated/tasks/Row";
import type { Since } from "../../ipc/generated/tasks/Since";
import type { Task } from "../../ipc/generated/tasks/Task";
import { recordsOf } from "../../testing/values.test-support";
import { EPIC_NOTE } from "./agentWords";
import { timeAnswer, briefAnswer, changedAnswer, copiedAnswer, createdAnswer, fullAnswer, hitsAnswer, listAnswer, pastAnswer, rowAnswer, savedOf, sinceAnswer } from "./agentAnswerView";

const more = { comments: 0, history: 1, briefVersions: 0 };
const row: Row = {
  id: "task-2",
  teamId: null,
  assignmentV: 4,
  authorTeamId: "team-1",
  title: "Review",
  status: "todo",
  priority: "normal",
  assignee: null,
  author: "lead",
  blockedBy: ["task-1"],
  labels: [],
  issuable: false,
  artifacts: 0,
  updated: 5,
  more,
};
/** Today's row keys, in their order. */
const ROW_KEYS = ["id", "title", "status", "priority", "teamId", "assignmentV", "assignee", "author", "authorTeamId", "blockedBy", "labels", "issuable", "artifacts", "updated", "more"];

describe("an agent's answer from what the board's machine answers", () => {
  it("lays a row out in today's order, how its subtasks stand and the task it is under only where they are", () => {
    expect(Object.keys(rowAnswer(row))).toEqual(ROW_KEYS);
    const subtasks = { done: 1, open: 1, cancelled: 0 };
    expect(Object.keys(rowAnswer({ ...row, subtasks }))).toEqual(["id", "title", "subtasks", ...ROW_KEYS.slice(2)]);
    expect(rowAnswer({ ...row, subtasks }).subtasks).toEqual(subtasks);
    expect(Object.keys(rowAnswer({ ...row, parent: "task-3" }))).toEqual(["id", "title", "parent", ...ROW_KEYS.slice(2)]);
    expect(listAnswer([row], null)).toEqual({ count: 1, tasks: [rowAnswer(row)] });
    expect(listAnswer([row], "epic")).not.toHaveProperty("note");
    expect(listAnswer([], "epic")).toEqual({ count: 0, note: EPIC_NOTE.listed("epic", 0), tasks: [] });
  });

  it("says a moment in ISO 8601, UTC, to the second and never after it", () => {
    expect(timeAnswer(Date.UTC(2026, 11, 22, 2, 38, 55, 999))).toBe("2026-12-22T02:38:55Z");
    expect(timeAnswer(Date.UTC(2026, 11, 22, 2, 38, 55))).toBe("2026-12-22T02:38:55Z");
    expect(rowAnswer({ ...row, updated: 61_500 }).updated).toBe("1970-01-01T00:01:01Z");
  });

  it("names a copy's source by its key, gone, or nothing, and keeps a task's thread only where the board gave it", () => {
    const full: Full = {
      id: "task-4",
      teamId: "team-1",
      assignmentV: 0,
      title: "Copy",
      body: "",
      bodyV: 1,
      status: "todo",
      priority: "normal",
      assignee: null,
      author: "lead",
      artifacts: [],
      labels: [],
      created: 1,
      updated: 1,
      parent: null,
      more,
      blockedBy: [],
      issuable: true,
      blockers: [],
      unblocks: [],
      copiedFrom: { kind: "task", id: "task-1" },
      copies: [],
    };
    expect(fullAnswer(full).copiedFrom).toBe("task-1");
    expect(fullAnswer({ ...full, copiedFrom: { kind: "gone" } }).copiedFrom).toBe("gone");
    expect(fullAnswer({ ...full, copiedFrom: null }).copiedFrom).toBeNull();
    expect(fullAnswer(full)).not.toHaveProperty("comments");
    const told = fullAnswer({ ...full, created: 1_000, updated: 2_000, comments: [{ n: 1, at: 1_500, from: "lead", body: "Hi" }] });
    expect(told).toMatchObject({ created: "1970-01-01T00:00:01Z", updated: "1970-01-01T00:00:02Z", comments: [{ at: "1970-01-01T00:00:01Z" }] });
    expect(Object.keys(fullAnswer({ ...full, comments: [] }))).toEqual([
      "id", "title", "body", "bodyV", "status", "priority", "teamId", "assignmentV", "assignee", "author", "artifacts", "labels", "created", "updated",
      "parent", "comments", "more", "blockedBy", "issuable", "blockers", "unblocks", "copiedFrom", "copies",
    ]);
    const held = fullAnswer({ ...full, subtasks: { done: 0, open: 1, cancelled: 0 }, waitingParent: { id: "task-6", blockers: ["task-3"] } });
    expect(held).toMatchObject({ subtasks: { done: 0, open: 1, cancelled: 0 }, waitingParent: { id: "task-6", blockers: ["task-3"] } });
  });

  it("says a task's past without the kind the board tags it with", () => {
    const log = [{ at: 1, from: "lead", system: false, field: "status" as const, was: "todo", now: "done" }];
    expect(pastAnswer({ kind: "log", id: "task-1", log, more })).toEqual({ id: "task-1", log: [{ ...log[0], at: "1970-01-01T00:00:00Z" }], more });
    const comments = [{ n: 1, at: 1_000, from: "lead", body: "Hi" }];
    expect(pastAnswer({ kind: "comments", id: "task-1", comments, more })).toEqual({ id: "task-1", comments: [{ ...comments[0], at: "1970-01-01T00:00:01Z" }], more });
    expect(pastAnswer({ kind: "briefs", id: "task-1", current: 2, briefs: [{ v: 1, body: "" }], more })).toEqual({ id: "task-1", current: 2, briefs: [{ v: 1, body: "" }], more });
  });

  it("puts what changed after a row, and where a hit matched in today's words", () => {
    const transitions = [
      { seq: 1, rev: 6, fromTeamId: null, toTeamId: "team-2" },
      { seq: 2, rev: 6, fromTeamId: "team-2", toTeamId: null },
    ];
    const since: Since = { ...row, changed: { new: false, comments: 1, fields: ["team"], transitions } };
    expect(sinceAnswer([since])).toMatchObject({ tasks: [{ id: row.id, teamId: null, assignmentV: 4, changed: { transitions } }] });
    expect(Object.keys(recordsOf(sinceAnswer([since]).tasks, "the rows")[0] ?? {})).toEqual([...ROW_KEYS, "changed"]);
    const hit = (matched: Hit["matched"]): Hit => ({ ...row, matched, snippet: "…brief…" });
    const hits = recordsOf(hitsAnswer([hit({ kind: "brief" }), hit({ kind: "comment", n: 3 })], null).hits, "the hits");
    expect(hits.map((one) => one.matched)).toEqual(["brief", "comment 3"]);
    expect(Object.keys(hits[0] ?? {})).toEqual([...ROW_KEYS, "matched", "snippet"]);
    expect(briefAnswer({ board: { todo: 1 }, waitingOnYou: [row], labels: [{ label: "docs", count: 2 }] })).toEqual({
      board: { todo: 1 },
      waitingOnYou: [rowAnswer(row)],
      labels: [{ label: "docs", tasks: 2 }],
    });
  });

  it("answers a write with its notes, its counts and the store's rev, and says whether the board tries again", () => {
    const task: Task = {
      uid: "uid-1",
      id: "task-1",
      teamId: "team-1",
      assignmentV: 0,
      kind: "task",
      title: "One",
      body: "",
      bodyV: 1,
      briefs: [],
      status: "todo",
      priority: "normal",
      assignee: null,
      author: "lead",
      artifacts: [],
      labels: [],
      comments: [{ n: 1, at: 1, from: "lead", body: "Hi" }],
      log: [],
      created: 1,
      updated: 1,
    };
    const saved = savedOf(null, true);
    expect(createdAnswer(task, { by: "lead", parent: null, kind: "task" }, saved, 7)).toEqual({
      id: "task-1",
      teamId: "team-1",
      assignmentV: 0,
      status: "todo",
      priority: "normal",
      assignee: null,
      saved: true,
      note: "in the pool; nobody is told",
      more: { comments: 1, history: 0, briefVersions: 0 },
      rev: 7,
    });
    const old = createdAnswer(task, { by: "lead", parent: "task-3", kind: "epic" }, savedOf(null, true), 7);
    expect(old).toMatchObject({ parent: "task-3", note: `in the pool; nobody is told${EPIC_NOTE.created("epic")}` });
    expect(createdAnswer({ ...task, assignee: "impl-1" }, { by: "impl-1", parent: null, kind: undefined }, saved, 7).note).toBe("assigned to you");
    expect(hitsAnswer([], "epic")).toEqual({ count: 0, note: EPIC_NOTE.listed("epic", 0), hits: [] });
    expect(copiedAnswer(task, "task-9", [], saved, 7).note).toBe("copied from task-9, in the team's pool");
    const stuck = savedOf({ code: "forgotten" }, false);
    expect(stuck.saved).toBe(false);
    const commented = { ...task, comments: [{ n: 1, at: 1, from: "lead", body: "a" }, { n: 4, at: 2, from: "lead", body: "b" }] };
    expect(changedAnswer(commented, ["status"], true, saved, 7)).toMatchObject({ changed: ["status"], comment: 4 });
    expect(changedAnswer(commented, ["status"], false, saved, 7)).not.toHaveProperty("comment");
    expect(changedAnswer(task, ["status"], false, stuck, 7).note).toBe(
      "— NOT saved to disk yet (what it was for is closed — nothing more is written for it); the board keeps it in memory, and nothing tries it again",
    );
  });
});
