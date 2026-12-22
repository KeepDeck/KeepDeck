import { describe, expect, it } from "vitest";
import { IDLE, dragOutlived, liftRow } from "./rowDrag";
import { DIALOG_WORDS, escapeTarget, focusAfter, focusOn, selectionAfterClick, teamControlView } from "./dialogState";

describe("dialogState", () => {
  it("Escape peels what is open over the dialog, then the form, then the wide view, then the task, then the dialog", () => {
    expect(escapeTarget({ composing: true, layerOpen: true, wide: true, detailOpen: true })).toBe("layer");
    expect(escapeTarget({ composing: true, layerOpen: false, wide: true, detailOpen: true })).toBe("form");
    expect(escapeTarget({ composing: false, layerOpen: true, wide: true, detailOpen: true })).toBe("layer");
    expect(escapeTarget({ composing: false, layerOpen: false, wide: true, detailOpen: true })).toBe("wide");
    expect(escapeTarget({ composing: false, layerOpen: false, wide: false, detailOpen: true })).toBe("detail");
    expect(escapeTarget({ composing: false, layerOpen: false, wide: false, detailOpen: false })).toBe("dialog");
  });

  it("a drag that outlived its task ends", () => {
    const flying = liftRow("task-1", 50, 50, { width: 1, offsetX: 0, offsetY: 0 }, new Set());
    expect(dragOutlived(flying, null)).toEqual(IDLE);
    expect(dragOutlived(flying, { id: "task-1" })).toBeNull();
    expect(dragOutlived(IDLE, null)).toBeNull();
  });

  it("a click opens a card or puts the open one away", () => {
    expect(selectionAfterClick(null, "task-1")).toBe("task-1");
    expect(selectionAfterClick("task-1", "task-1")).toBeNull();
    expect(selectionAfterClick("task-1", "task-2")).toBe("task-2");
  });

  it("the focus opens its task on its own workspace's board only", () => {
    const focus = { workspaceId: "ws-1", taskId: "task-7" };
    expect(focusOn(focus, "ws-1")).toBe("task-7");
    expect(focusOn(focus, "ws-2")).toBeNull();
    expect(focusOn(focus, null)).toBeNull();
    expect(focusOn(null, "ws-1")).toBeNull();
  });

  it("a board opens a task under its own workspace, and puts away only its own", () => {
    const focus = { workspaceId: "ws-1", taskId: "task-7" };
    expect(focusAfter(focus, "ws-2", "task-7")).toEqual({ workspaceId: "ws-2", taskId: "task-7" });
    expect(focusAfter(focus, "ws-1", null)).toBeNull();
    expect(focusAfter(focus, "ws-2", null)).toBe(focus);
    expect(focusAfter(null, "ws-1", null)).toBeNull();
  });

  it("the team control is a pick among several, the one team's name as a word, or nothing", () => {
    const teams = [
      { id: "team-1", name: "Tasks" },
      { id: "team-2", name: "Docs" },
    ];
    expect(teamControlView(teams, "team-2")).toEqual({
      kind: "pick",
      options: [
        { value: "team-1", label: "Tasks" },
        { value: "team-2", label: "Docs" },
      ],
      value: "team-2",
    });
    expect(teamControlView(teams, null)).toEqual({ kind: "none" });
    expect(teamControlView([teams[0]], "team-1")).toEqual({ kind: "word", name: "Tasks" });
    expect(teamControlView([], null)).toEqual({ kind: "none" });
  });

  it("says the bar's and the head's words by state", () => {
    expect([DIALOG_WORDS.title, DIALOG_WORDS.team, DIALOG_WORDS.newTask, DIALOG_WORDS.close]).toEqual(["Tasks", "Team", "+ Task", "Close tasks"]);
    expect(DIALOG_WORDS.wideTip(false)).toBe("Expand — J / K: next and previous task");
    expect(DIALOG_WORDS.wideTip(true)).toBe("Collapse — J / K: next and previous task");
    expect(DIALOG_WORDS.closeTip).toBe("Close — J / K: next and previous task");
  });
});
