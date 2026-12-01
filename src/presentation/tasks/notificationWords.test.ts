import { describe, expect, it } from "vitest";
import type { TaskHead } from "../../ipc/generated/tasks/TaskHead";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import { createdWords, movedWordsIn, transferredWords } from "./notificationWords";
import { publishedFacts } from "./published.test-support";

/** A task's head as the words read it: `task-1`, to do, unassigned. */
function head(fields: Partial<Pick<TaskHead, "id" | "title" | "status" | "assignee">> = {}): Pick<TaskHead, "id" | "title" | "status" | "assignee"> {
  return { id: "task-1", title: "Draft", status: "todo", assignee: null, ...fields };
}

describe("a move's words on a board that publishes its open statuses", () => {
  const { open } = publishedFacts();
  const title = (from: TaskStatus, to: TaskStatus) => movedWordsIn(head({ status: to }), from, "web", open).title;

  it("say reopened only of a task that was closed, by the board's own open statuses", () => {
    expect(title("done", "todo")).toBe("task-1 reopened");
    expect(title("cancelled", "todo")).toBe("task-1 reopened");
    expect(title("backlog", "todo")).toBe("task-1 is ready to start");
    expect(title("done", "backlog")).toBe("task-1 reopened into the backlog");
    // Work sent back to the queue was never closed: it is not "reopened".
    for (const from of ["in-progress", "blocked", "review"] as const) {
      expect(title(from, "todo")).toBe("task-1 is back in the queue");
      expect(title(from, "backlog")).toBe("task-1 moved to the backlog");
    }
    expect(title("todo", "backlog")).toBe("task-1 moved to the backlog");
    // Whatever the board calls open decides it.
    expect(movedWordsIn(head(), "review", "web", []).title).toBe("task-1 reopened");
  });

  it("name each move by where it went, and where it came from where that matters", () => {
    // Started from the ladder's start — waiting, or parked — not "back".
    expect(title("todo", "in-progress")).toBe("task-1 started");
    expect(title("backlog", "in-progress")).toBe("task-1 started");
    expect(title("review", "in-progress")).toBe("task-1 back in progress");
    expect(movedWordsIn(head({ status: "blocked" }), "in-progress", "web", open).severity).toBe("warning");
    expect(movedWordsIn(head({ status: "review", assignee: "impl-1" }), "in-progress", "web", open).body).toBe("Draft · impl-1 · web");
  });
});

describe("the board's notification words", () => {
  it("says a task put on the board, or parked in the backlog — not one to take", () => {
    expect(createdWords(head({ title: "Idea" }), "impl-1", "web").title).toBe("impl-1 put a task on web's board");
    expect(createdWords(head({ status: "backlog" }), "impl-1", "web").title).toBe("impl-1 parked a task in web's backlog");
    expect(createdWords(head(), null, "web").title).toBe("an agent put a task on web's board");
    // A copy says what it is a copy of.
    expect(createdWords(head({ id: "task-9" }), "impl-1", "web", "task-1").title).toBe("impl-1 put a copy of task-1 on web's board");
  });

  it("says an agent's transfer: from which team to which", () => {
    expect(transferredWords(head({ id: "task-4", title: "Hand over" }), "lead", "api", "web")).toEqual({
      title: "lead moved task-4 from api to web",
      body: "Hand over · unassigned · web",
      severity: "info",
    });
  });
});
