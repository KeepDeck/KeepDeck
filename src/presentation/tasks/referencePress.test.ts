import { describe, expect, it } from "vitest";
import type { BoardView, ViewStage } from "./boardView";
import { heldAt } from "./published.test-support";
import { referencePress } from "./referencePress";

const at = (stage: ViewStage): BoardView => ({ ws: "ws-1", life: 1, version: 9, stage });

describe("a press on a task's number in a terminal", () => {
  const held = at({ kind: "ready", board: heldAt(1, 9).board });

  it("opens a task the board on screen has", () => {
    expect(referencePress("task-1", true, held)).toEqual({ kind: "open" });
  });

  it("says that the board has no such task, and opens nothing", () => {
    expect(referencePress("task-99", true, held)).toEqual({ kind: "say", words: "task-99 is not on this workspace's board" });
  });

  it("opens on a board that is not held: whether it has the task is not known, and Tasks says how it stands", () => {
    for (const view of [null, at({ kind: "loading" }), at({ kind: "unreadable", fault: { kind: "failed", cause: { code: "busy" } } })]) {
      expect(referencePress("task-99", true, view)).toEqual({ kind: "open" });
    }
  });

  it("says that Tasks is off, whatever was held of the board", () => {
    expect(referencePress("task-1", false, held)).toEqual({ kind: "say", words: "Tasks is off" });
  });
});
