import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { addBlocker, addLabel, attachArtifact, blockerLink, changeRequest, detachArtifact, linkedTask, pickedChange, removeBlocker, removeLabel } from "./changes";
import { boardOf, task } from "./madeBoard.test-support";

describe("the changes a person's act asks the board for", () => {
  it("put one thing on and take it off, as asked: a label, a blocker, an artifact", () => {
    expect(attachArtifact("art-1")).toEqual({ kind: "addArtifact", id: "art-1" });
    expect(detachArtifact("art-1")).toEqual({ kind: "removeArtifact", id: "art-1" });
    expect(addLabel("Copy Edit")).toEqual({ kind: "addLabel", label: "Copy Edit" });
    expect(removeLabel("docs")).toEqual({ kind: "removeLabel", label: "docs" });
    expect(addBlocker("task-1")).toEqual({ kind: "addBlocker", id: "task-1" });
    expect(removeBlocker("task-1")).toEqual({ kind: "removeBlocker", id: "task-1" });
  });

  it("link two tasks on the waiting one, whichever side the link was asked from", () => {
    expect(blockerLink("task-2", "task-1", "blocked-by")).toEqual({ taskId: "task-2", change: addBlocker("task-1") });
    expect(blockerLink("task-1", "task-2", "blocks")).toEqual({ taskId: "task-2", change: addBlocker("task-1") });
  });

  it("make a task linked at once with the one it is made from, on its team", () => {
    const from = { id: "task-1", teamId: "team-1", assignmentV: 4 };
    expect(linkedTask(from, "subtask", "Draft it", "uid-9")).toEqual({ kind: "create", task: { title: "Draft it", teamId: "team-1", parent: "task-1", parentAssignmentV: 4 }, uid: "uid-9" });
    expect(linkedTask(from, "blocker", "Draft it", "uid-9")).toEqual({ kind: "create", task: { title: "Draft it", teamId: "team-1", blocksAssignmentV: 4 }, uid: "uid-9", blocks: "task-1" });
  });

  it("sends the versions of the child and both parents on a move", () => {
    const board = boardOf(
      task(1, "todo", {}, { assignmentV: 7 }),
      task(2, "todo", { epic: "task-1" }, { assignmentV: 2 }),
      task(3, "todo", {}, { teamId: null, assignmentV: 5 }),
    );
    expect(changeRequest(board, "task-2", { kind: "parent", to: "task-3" })).toMatchObject({
      expectedAssignmentV: 2, expectedParent: "task-1", oldParentAssignmentV: 7, parentAssignmentV: 5,
    });
  });

  it("guards a full blocker replacement with the set shown before the edit", () => {
    const board = boardOf(task(1, "todo", { blockedBy: ["task-2"] }));
    expect(changeRequest(board, "task-1", { kind: "blockedBy", to: [] })).toMatchObject({ expectedBlockers: ["task-2"] });
    expect(changeRequest(board, "task-1", addBlocker("task-3"))).not.toHaveProperty("expectedBlockers");
  });

  it("are what a press in each pick asks for, on the task the change is made on", () => {
    const asked = (...press: Parameters<typeof pickedChange>) => {
      const { taskId, change } = present(pickedChange(...press), "a change");
      return [taskId, change];
    };
    expect(asked("task-1", "status", "done", false)).toEqual(["task-1", { kind: "status", to: "done" }]);
    expect(asked("task-1", "priority", "high", false)).toEqual(["task-1", { kind: "priority", to: "high" }]);
    expect([pickedChange("task-1", "status", "later", false), pickedChange("task-1", "priority", "later", false)]).toEqual([null, null]);
    expect(asked("task-1", "parent", "task-6", false)).toEqual(["task-1", { kind: "parent", to: "task-6" }]);
    expect(asked("task-1", "parent", "", false)).toEqual(["task-1", { kind: "parent", to: null }]);
    expect(asked("task-1", "assignee", "", false)).toEqual(["task-1", { kind: "assign", assignee: null }]);
    expect(asked("task-1", "label", "docs", false)).toEqual(["task-1", addLabel("docs")]);
    expect(asked("task-1", "label", "docs", true)).toEqual(["task-1", removeLabel("docs")]);
    expect(asked("task-1", "artifact", "art-1", false)).toEqual(["task-1", attachArtifact("art-1")]);
    expect(asked("task-1", "artifact", "art-1", true)).toEqual(["task-1", detachArtifact("art-1")]);
    expect(asked("task-1", "blocked-by", "task-2", false)).toEqual(["task-1", addBlocker("task-2")]);
    expect(asked("task-1", "blocked-by", "task-2", true)).toEqual(["task-1", removeBlocker("task-2")]);
    expect(asked("task-1", "blocks", "task-2", false)).toEqual(["task-2", addBlocker("task-1")]);
    expect(asked("task-1", "blocks", "task-2", true)).toEqual(["task-2", removeBlocker("task-1")]);
    expect(asked("task-6", "subtask", "task-2", false)).toEqual(["task-2", { kind: "parent", to: "task-6" }]);
    expect(asked("task-6", "subtask", "task-2", true)).toEqual(["task-2", { kind: "parent", to: null }]);
  });
});
