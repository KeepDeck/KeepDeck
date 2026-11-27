import { describe, expect, it } from "vitest";
import { task } from "../../domain/tasks/testSupport";
import { createdWords, movedWords, movedWordsIn, transferredWords } from "./notificationWords";
import { publishedFacts } from "./published.test-support";

describe("a move's words on a board that publishes its open statuses", () => {
  it("say reopened only of a task that was closed, by the board's own open statuses", () => {
    const { open } = publishedFacts();
    const moved = (from: "done" | "review" | "backlog", status: "todo" | "backlog") => movedWordsIn(task({ id: "task-1", status }), from, "web", open).title;
    expect(moved("done", "todo")).toBe("task-1 reopened");
    expect(moved("review", "todo")).toBe("task-1 is back in the queue");
    expect(moved("backlog", "todo")).toBe("task-1 is ready to start");
    expect(moved("done", "backlog")).toBe("task-1 reopened into the backlog");
    expect(moved("review", "backlog")).toBe("task-1 moved to the backlog");
    // Whatever the board calls open decides it.
    expect(movedWordsIn(task({ id: "task-1", status: "todo" }), "review", "web", []).title).toBe("task-1 reopened");
  });
});

describe("the board's notification words", () => {
  it("says a task put on the board, or parked in the backlog — not one to take", () => {
    expect(createdWords(task({ id: "task-1", title: "Idea" }), "impl-1", "web").title).toBe("impl-1 put a task on web's board");
    expect(createdWords(task({ id: "task-1", status: "backlog" }), "impl-1", "web").title).toBe("impl-1 parked a task in web's backlog");
    expect(createdWords(task({ id: "task-1" }), null, "web").title).toBe("an agent put a task on web's board");
    // A copy says what it is a copy of.
    expect(createdWords(task({ id: "task-9" }), "impl-1", "web", "task-1").title).toBe("impl-1 put a copy of task-1 on web's board");
  });

  it("names each move by where it went, and where it came from where that matters", () => {
    const title = (from: Parameters<typeof movedWords>[1], to: Parameters<typeof task>[0]["status"]) =>
      movedWords(task({ id: "task-1", status: to }), from, "web").title;
    expect(title("todo", "backlog")).toBe("task-1 moved to the backlog");
    expect(title("backlog", "todo")).toBe("task-1 is ready to start");
    expect(title("done", "todo")).toBe("task-1 reopened");
    expect(title("cancelled", "todo")).toBe("task-1 reopened");
    // Work sent back to the queue was never closed: it is not "reopened".
    for (const from of ["in-progress", "blocked", "review"] as const) {
      expect(title(from, "todo")).toBe("task-1 is back in the queue");
      expect(title(from, "backlog")).toBe("task-1 moved to the backlog");
    }
    expect(title("done", "backlog")).toBe("task-1 reopened into the backlog");
    // Started from the ladder's start — waiting, or parked — not "back".
    expect(title("todo", "in-progress")).toBe("task-1 started");
    expect(title("backlog", "in-progress")).toBe("task-1 started");
    expect(title("review", "in-progress")).toBe("task-1 back in progress");
    expect(movedWords(task({ id: "task-1", status: "blocked" }), "in-progress", "web").severity).toBe("warning");
  });

  it("says an agent's transfer: from which team to which", () => {
    expect(transferredWords(task({ id: "task-4", title: "Hand over" }), "lead", "api", "web")).toEqual({
      title: "lead moved task-4 from api to web",
      body: "Hand over · unassigned · web",
      severity: "info",
    });
  });
});
