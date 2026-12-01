import { describe, expect, it } from "vitest";
import { assigneeOf, draftUnder, emptyDraft, newTaskOf, pickedOrNone, takesAnEpicOn } from "./formDraft";
import { publishedFacts } from "./published.test-support";

describe("formDraft", () => {
  it("an empty pick is none — the pool for an assignee — and the draft is handed over as picked", () => {
    const { underEpic } = publishedFacts();
    expect(assigneeOf("")).toBeNull();
    expect(assigneeOf("impl-1")).toBe("impl-1");
    expect([pickedOrNone(""), pickedOrNone("task-3")]).toEqual([null, "task-3"]);
    const draft = { ...emptyDraft("normal"), title: "Draft" };
    expect(newTaskOf({ ...draft, assignee: "impl-2", priority: "high" }, underEpic)).toMatchObject({ assignee: "impl-2", priority: "high" });
    // Parked from the form: it starts in the backlog.
    expect(newTaskOf({ ...draft, status: "backlog" }, underEpic).status).toBe("backlog");
  });
});

describe("a draft on a board that publishes its defaults", () => {
  it("opens at the board's default priority, in the epic it was opened in", () => {
    const { defaultPriority } = publishedFacts();
    expect(draftUnder(null, defaultPriority)).toEqual({ ...emptyDraft(defaultPriority) });
    expect(draftUnder(null, "low").priority).toBe("low");
    expect(draftUnder("task-3", defaultPriority).parent).toBe("task-3");
  });

  it("goes under an epic only as a kind the board puts under one, and hands the board its new task", () => {
    const { underEpic } = publishedFacts();
    expect([takesAnEpicOn({ kind: "task" }, underEpic), takesAnEpicOn({ kind: "epic" }, underEpic)]).toEqual([true, false]);
    const draft = { ...emptyDraft("normal"), title: "Plan", assignee: "", parent: "task-3" };
    expect(newTaskOf(draft, underEpic)).toEqual({ title: "Plan", body: "", assignee: null, priority: "normal", status: "todo", kind: "task", parent: "task-3" });
    // An epic picked, then the kind turned to epic: it goes under none.
    expect(newTaskOf({ ...draft, kind: "epic" }, underEpic)).not.toHaveProperty("parent");
    expect(newTaskOf(draft, [])).not.toHaveProperty("parent");
  });
});
