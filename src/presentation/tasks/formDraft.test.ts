import { describe, expect, it } from "vitest";
import { assigneeOf, draftAfterPick, draftUnder, emptyDraft, newTaskOf, pickedOrNone, takesAnEpicOn } from "./formDraft";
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

  it("sends the labels, the blockers and the artifacts picked, and none that were not; an epic keeps them and drops its own", () => {
    const { underEpic } = publishedFacts();
    const picked = { ...emptyDraft("normal"), parent: "task-3", labels: ["docs"], blockedBy: ["task-1", "task-2"], artifacts: ["plan"] };
    const three = { labels: ["docs"], blockedBy: ["task-1", "task-2"], artifacts: ["plan"] };
    expect(newTaskOf(picked, underEpic)).toMatchObject({ ...three, parent: "task-3" });
    const epic = newTaskOf({ ...picked, kind: "epic" }, underEpic);
    expect(epic).toMatchObject(three);
    expect(epic).not.toHaveProperty("parent");
    const none = newTaskOf(emptyDraft("normal"), underEpic);
    for (const field of Object.keys(three)) expect(none).not.toHaveProperty(field);
  });
});

describe("a pick made for a task not made yet", () => {
  const draft = emptyDraft("normal");

  it("stands in the draft: one epic and one assignee, labels, blockers and artifacts put on and taken off", () => {
    expect(draftAfterPick(draft, "epic", "task-6", false, 5).parent).toBe("task-6");
    expect(draftAfterPick({ ...draft, assignee: "impl-1" }, "assignee", "", false, 5).assignee).toBe("");
    for (const [pick, field] of [["label", "labels"], ["blocked-by", "blockedBy"], ["artifact", "artifacts"]] as const) {
      const two = draftAfterPick(draftAfterPick(draft, pick, "a", false, 5), pick, "b", false, 5);
      expect(two).toEqual({ ...draft, [field]: ["a", "b"] });
      expect(draftAfterPick(two, pick, "a", true, 5)[field]).toEqual(["b"]);
      // Pressed twice before it was drawn: once is enough.
      expect(draftAfterPick(two, pick, "b", false, 5)).toEqual(two);
    }
  });

  it("takes no label over the most a task may hold, and still takes one off", () => {
    const full = { ...draft, labels: ["a", "b"] };
    expect(draftAfterPick(full, "label", "c", false, 2)).toEqual(full);
    expect(draftAfterPick(full, "label", "a", true, 2).labels).toEqual(["b"]);
  });
});
