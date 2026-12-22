import { describe, expect, it } from "vitest";
import type { MoveKind } from "../../ipc/generated/tasks/MoveKind";
import type { TaskHead } from "../../ipc/generated/tasks/TaskHead";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import { createdWords, movedWords, transferredWords } from "./notificationWords";

/** A task's head as the words read it: `task-1`, to do, unassigned. */
function head(fields: Partial<Pick<TaskHead, "id" | "title" | "status" | "assignee">> = {}): Pick<TaskHead, "id" | "title" | "status" | "assignee"> {
  return { id: "task-1", title: "Draft", status: "todo", assignee: null, ...fields };
}

describe("a move's words", () => {
  const title = (step: MoveKind, status: TaskStatus = "todo") => movedWords(head({ status }), step, "web").title;

  it("say what each kind of move did to the task", () => {
    const said: Record<MoveKind, string> = {
      queue: "task-1 is ready to start",
      park: "task-1 moved to the backlog",
      start: "task-1 started",
      handIn: "task-1 is ready for review",
      sendBack: "task-1 was sent back",
      takeBack: "task-1 back in progress",
      unblock: "task-1 back in progress",
      accept: "task-1 accepted",
      block: "task-1 is blocked",
      reopen: "task-1 reopened",
      cancel: "task-1 cancelled",
      transfer: "task-1 went to another team",
    };
    const steps: MoveKind[] = ["queue", "park", "start", "handIn", "sendBack", "takeBack", "unblock", "accept", "block", "reopen", "cancel", "transfer"];
    expect(Object.fromEntries(steps.map((step) => [step, title(step)]))).toEqual(said);
    expect(title("reopen", "backlog")).toBe("task-1 reopened into the backlog");
  });

  it("name the task, who has it and its team under that", () => {
    expect(movedWords(head({ status: "review", assignee: "impl-1" }), "handIn", "web").body).toBe("Draft · impl-1 · web");
    expect(movedWords(head(), "queue", "web").body).toBe("Draft · unassigned · web");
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
    });
  });
});
