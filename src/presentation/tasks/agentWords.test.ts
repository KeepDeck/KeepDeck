import { describe, expect, it } from "vitest";
import { EPIC_NOTE, copiedNote, handedNote, notCarriedText, placedNote, unsavedNote, toolWords, BAD_ARGUMENT, type ToolRules } from "./agentWords";

describe("the words beside a write's answer to an agent", () => {
  it("say where a task landed, and that the board tells nobody", () => {
    expect(placedNote({ id: "task-1", assignee: null })).toBe("in the team's pool — anyone on the team may take it; nobody is told by the board");
    expect(placedNote({ id: "task-2", assignee: "impl-1" })).toBe("assigned to impl-1 — the board tells nobody; you can tell them with mail.send, naming task-2");
  });

  it("say what a copy came from, where it waits, and what it left at its default", () => {
    expect(copiedNote("task-1", false, [])).toBe("copied from task-1, in the team's pool");
    expect(copiedNote("task-1", true, [{ field: "parent", was: "task-3" }])).toBe(
      "copied from task-1, parked in the team's backlog; not carried over: the parent task-3 — it is closed, and open work goes under no closed task",
    );
    expect(notCarriedText([])).toBeNull();
    expect(notCarriedText([{ field: "priority", was: "high" }, { field: "labels", was: "docs" }])).toBe(
      "not carried over: priority (high) — yours to set at creation is normal; labels (docs) — a pool task's are set by whoever runs the team's board",
    );
  });

  it("say who a handed task's new team and old holder are to be told by, at the addresses the asker writes to them at", () => {
    expect(handedNote("web", "task-4", null, ["lead@team-2"])).toBe("on web's board now, unassigned — the board tells nobody; tell lead@team-2 with mail.send, naming task-4");
    expect(handedNote("web", "task-4", "impl-1", ["lead@team-2", "docs-1@team-2"])).toBe(
      "on web's board now, unassigned — the board tells nobody; tell lead@team-2 or docs-1@team-2 with mail.send, naming task-4, and impl-1, who held it",
    );
    // Nobody there runs it: the asker's user is the one left to tell.
    expect(handedNote("web", "task-4", null, [])).toBe("on web's board now, unassigned — the board tells nobody; nobody on web runs it right now, so tell your user, naming task-4");
  });

  it("say a write not saved yet, and whether the board tries it again", () => {
    expect(unsavedNote(true, null, true)).toBe("");
    expect(unsavedNote(false, "the disk is full", true)).toBe(" — NOT saved to disk yet (the disk is full); the board keeps it in memory and retries");
    expect(unsavedNote(false, "a bad row", false)).toBe(" — NOT saved to disk yet (a bad row); the board keeps it in memory, and nothing tries it again");
    expect(unsavedNote(false, null, true)).toContain("(unknown)");
  });
});

describe("the old word epic", () => {
  it("is answered with what it means now, and a call without it with nothing", () => {
    expect(EPIC_NOTE.created("epic")).toBe("; made as a plain task: there are no epics any more — name it as the parent of others, and they are its subtasks");
    expect(EPIC_NOTE.listed("epic")).toBe("kind=epic lists the tasks with subtasks now — one made as an epic is here once it has any");
    expect([EPIC_NOTE.created("task"), EPIC_NOTE.created(undefined), EPIC_NOTE.listed("task"), EPIC_NOTE.listed(null)]).toEqual(["", "", null, null]);
  });
});

describe("the tools' texts", () => {
  const rules: ToolRules = {
    statuses: ["todo", "review", "done"],
    open: ["todo", "review"],
    priorities: ["high", "low"],
    caps: { title: 11, body: 22, comment: 33, labels: 44, label: 55 },
    steps: [["todo", "review"]],
    pool: "nobody",
  };

  it("say the board's rules as the board hands them over", () => {
    const words = toolWords(rules, 7);
    expect(words.update.args.status).toMatch(/^todo \| review \| done\. Your own task: todo → review\. /);
    expect(words.update.args.assignee).toContain('"nobody" or "none" to unassign');
    expect(words.search.args.limit).toContain("7 by default");
    expect(words.create.args.title).toContain("≤11 characters");
    expect(words.create.args.body).toContain("≤22 characters");
    expect(words.comment.args.body).toContain("≤33 characters");
    expect(words.create.args.labels).toMatch(/at most 44 words .*≤55 characters/);
    expect(words.update.args.priority).toBe("high | low");
    expect(words.list.title).toContain("Closed work (done) only when");
    expect(BAD_ARGUMENT.noStatuses(rules)).toBe("name the statuses you want — one or several of todo, review, done (closed work is done)");
  });
});
