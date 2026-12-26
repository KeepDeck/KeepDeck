import { describe, expect, it } from "vitest";
import { assigneeOf, draftAfterCreate, draftAfterPick, draftOn, draftOpened, emptyDraft, newTaskOf, pickedOrNone, titleWriting } from "./formDraft";
import { publishedFacts } from "./published.test-support";

describe("formDraft", () => {
  it("an empty pick is none — the pool for an assignee — and the draft is handed over as picked", () => {
    expect(assigneeOf("")).toBeNull();
    expect(assigneeOf("impl-1")).toBe("impl-1");
    expect([pickedOrNone(""), pickedOrNone("task-3")]).toEqual([null, "task-3"]);
    const draft = { ...emptyDraft("normal"), title: "Draft" };
    expect(newTaskOf({ ...draft, assignee: "impl-2", priority: "high" })).toMatchObject({ assignee: "impl-2", priority: "high" });
    // Parked from the form: it starts in the backlog.
    expect(newTaskOf({ ...draft, status: "backlog" }).status).toBe("backlog");
  });
});

describe("a draft on a board that publishes its defaults", () => {
  it("opens as it was left, and empty when nothing was typed", () => {
    const empty = emptyDraft(publishedFacts().defaultPriority);
    const typed = { ...empty, title: "Plan", parent: "task-3" };
    const nothing = { parent: null, title: "" };
    expect(draftOpened(null, nothing, empty)).toBeNull();
    expect(draftOpened(typed, nothing, empty)).toBe(typed);
    // Opened under a task and left: the parent alone does not wait.
    expect(draftOpened({ ...empty, parent: "task-3" }, nothing, empty)).toBeNull();
    expect(draftOpened({ ...empty, labels: ["docs"] }, nothing, empty)).not.toBeNull();
  });

  it("is begun under a parent, with a title, or with both, over all else that is kept of it", () => {
    const empty = emptyDraft(publishedFacts().defaultPriority);
    const typed = { ...empty, title: "Plan", body: "Why", parent: "task-3" };
    expect(draftOpened(typed, { parent: "task-6", title: "" }, empty)).toEqual({ ...typed, parent: "task-6" });
    expect(draftOpened(null, { parent: "task-6", title: "" }, empty)).toEqual({ ...empty, parent: "task-6" });
    expect(draftOpened(typed, { parent: null, title: "Ship" }, empty)).toEqual({ ...typed, title: "Ship" });
    expect(draftOpened(null, { parent: "task-6", title: "Ship" }, empty)).toEqual({ ...empty, parent: "task-6", title: "Ship" });
    // A parent the form was once opened under, with nothing typed, is not this one's.
    expect(draftOpened({ ...empty, parent: "task-3" }, { parent: null, title: "Ship" }, empty)).toEqual({ ...empty, title: "Ship" });
    expect([titleWriting(null), titleWriting({ ...empty, title: " " }), titleWriting({ ...empty, title: " Ship " })]).toEqual([null, null, "Ship"]);
  });

  it("is empty once its task was made, but for what was typed since", () => {
    const empty = emptyDraft("normal");
    const sent = { ...empty, title: "Plan", body: "All of it", parent: "task-3", labels: ["docs"] };
    expect(draftAfterCreate(sent, sent, empty)).toBeNull();
    expect(draftAfterCreate({ ...sent, title: "The next" }, sent, empty)).toEqual({ ...empty, title: "The next" });
    // Another parent picked meanwhile is no work of its own.
    expect(draftAfterCreate({ ...sent, parent: "task-6" }, sent, empty)).toBeNull();
    // Cancelled meanwhile: nothing comes back.
    expect(draftAfterCreate(null, sent, empty)).toBeNull();
  });

  it("is shown without what the board does not take, and says what that is", () => {
    const draft = { ...emptyDraft("normal"), title: "Plan", parent: "task-3", assignee: "impl-9", blockedBy: ["task-1", "task-2"], artifacts: ["plan", "gone"] };
    const board = { takesWork: () => false, onTeam: () => false, waitsOn: (id: string) => id === "task-1", hasArtifact: (slug: string) => slug === "plan" };
    expect(draftOn(draft, board)).toEqual({
      shown: { ...draft, parent: "", assignee: "", blockedBy: ["task-1"], artifacts: ["plan"] },
      gone: { parent: "task-3", assignee: "impl-9", blockedBy: ["task-2"], artifacts: ["gone"] },
    });
    // The parent open again: picked again.
    expect(draftOn(draft, { ...board, takesWork: () => true }).shown.parent).toBe("task-3");
    // Nothing picked is nothing gone.
    expect(draftOn(emptyDraft("normal"), board)).toEqual({ shown: emptyDraft("normal"), gone: { parent: null, assignee: null, blockedBy: [], artifacts: [] } });
  });

  it("hands the board its new task, under its parent when it has one, and of no kind", () => {
    const draft = { ...emptyDraft("normal"), title: "Plan", assignee: "", parent: "task-3" };
    expect(newTaskOf(draft)).toEqual({ title: "Plan", body: "", assignee: null, priority: "normal", status: "todo", parent: "task-3" });
    expect(newTaskOf({ ...draft, parent: "" })).not.toHaveProperty("parent");
  });

  it("sends the labels, the blockers and the artifacts picked, and none that were not", () => {
    const picked = { ...emptyDraft("normal"), parent: "task-3", labels: ["docs"], blockedBy: ["task-1", "task-2"], artifacts: ["plan"] };
    const three = { labels: ["docs"], blockedBy: ["task-1", "task-2"], artifacts: ["plan"] };
    expect(newTaskOf(picked)).toMatchObject({ ...three, parent: "task-3" });
    const none = newTaskOf(emptyDraft("normal"));
    for (const field of Object.keys(three)) expect(none).not.toHaveProperty(field);
  });
});

describe("a pick made for a task not made yet", () => {
  const draft = emptyDraft("normal");

  it("stands in the draft: one parent and one assignee, labels, blockers and artifacts put on and taken off", () => {
    expect(draftAfterPick(draft, "parent", "task-6", false, 5).parent).toBe("task-6");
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
