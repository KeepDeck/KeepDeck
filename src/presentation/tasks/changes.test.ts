import { describe, expect, it } from "vitest";
import { addBlocker, addLabel, attachArtifact, blockerLink, detachArtifact, removeBlocker, removeLabel } from "./changes";
import { heldAt } from "./published.test-support";
import { taskByKey } from "./boardView";

describe("the changes a person's act asks the board for", () => {
  it("attach and detach an artifact on the list as the task holds it", () => {
    const task = { artifacts: ["art-1"] };
    expect(attachArtifact(task, "art-2")).toEqual({ kind: "artifacts", to: ["art-1", "art-2"] });
    expect(detachArtifact(task, "art-1")).toEqual({ kind: "artifacts", to: [] });
    // Asked, not decided: the board says what a slug attached twice comes to.
    expect(attachArtifact(task, "art-1")).toEqual({ kind: "artifacts", to: ["art-1", "art-1"] });
  });

  it("put a label on and take it off, and a blocker likewise, as asked", () => {
    expect(addLabel("Copy Edit")).toEqual({ kind: "addLabel", label: "Copy Edit" });
    expect(removeLabel("docs")).toEqual({ kind: "removeLabel", label: "docs" });
    expect(addBlocker("task-1")).toEqual({ kind: "addBlocker", id: "task-1" });
    expect(removeBlocker("task-1")).toEqual({ kind: "removeBlocker", id: "task-1" });
  });

  it("link two published tasks on the waiting one, whichever side the link was asked from", () => {
    const { board } = heldAt(1, 9);
    const [first, second] = [taskByKey(board, "task-1"), taskByKey(board, "task-2")];
    if (!first || !second) throw new Error("two tasks on the board");
    expect(blockerLink(second.head, first.head, "blocked-by")).toEqual({ taskId: "task-2", change: addBlocker("task-1") });
    expect(blockerLink(first.head, second.head, "blocks")).toEqual({ taskId: "task-2", change: addBlocker("task-1") });
  });
});
