import { describe, expect, it } from "vitest";
import { assigneeOf, draftAfterCreate, draftAfterPick, draftBegun, draftOn, draftOpened, emptyDraft, newTaskOf, pickedOrNone, takesAnEpicOn, titleWriting } from "./formDraft";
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
  it("opens as it was left, in the epic it is opened in, and empty when nothing was typed", () => {
    const empty = emptyDraft(publishedFacts().defaultPriority);
    const typed = { ...empty, title: "Plan", parent: "task-3" };
    expect(draftOpened(null, null, empty)).toBeNull();
    expect(draftOpened(typed, null, empty)).toBe(typed);
    expect(draftOpened(typed, "task-6", empty)).toEqual({ ...typed, parent: "task-6" });
    expect(draftOpened(null, "task-6", empty)).toEqual({ ...empty, parent: "task-6" });
    // An epic goes under none: opened in one, it is a task.
    expect(draftOpened({ ...typed, kind: "epic" }, "task-6", empty)).toMatchObject({ kind: "task", parent: "task-6" });
    // Opened in an epic and left: the epic alone does not wait.
    expect(draftOpened({ ...empty, parent: "task-3" }, null, empty)).toBeNull();
    expect(draftOpened({ ...empty, labels: ["docs"] }, null, empty)).not.toBeNull();
  });

  it("is begun as work or an epic with a title, over what is kept of it but its title", () => {
    const empty = emptyDraft(publishedFacts().defaultPriority);
    expect(draftBegun(null, { as: "epic", title: "Ship" }, empty)).toEqual({ ...empty, kind: "epic", title: "Ship" });
    expect(draftBegun({ ...empty, body: "Why" }, { as: "task", title: "Ship" }, empty)).toEqual({ ...empty, body: "Why", title: "Ship" });
    // An epic the form was once opened in, with nothing typed, is not this one's.
    expect(draftBegun({ ...empty, parent: "task-3" }, { as: "task", title: "Ship" }, empty)).toEqual({ ...empty, title: "Ship" });
    expect(draftBegun({ ...empty, title: "Kept" }, { as: "task", title: "" }, empty).title).toBe("Kept");
    expect([titleWriting(null), titleWriting({ ...empty, title: " " }), titleWriting({ ...empty, title: " Ship " })]).toEqual([null, null, "Ship"]);
  });

  it("is empty once its task was made, but for what was typed since", () => {
    const empty = emptyDraft("normal");
    const sent = { ...empty, title: "Plan", body: "All of it", parent: "task-3", labels: ["docs"] };
    expect(draftAfterCreate(sent, sent, empty)).toBeNull();
    expect(draftAfterCreate({ ...sent, title: "The next" }, sent, empty)).toEqual({ ...empty, title: "The next" });
    // Another epic picked meanwhile is no work of its own.
    expect(draftAfterCreate({ ...sent, parent: "task-6" }, sent, empty)).toBeNull();
    // Cancelled meanwhile: nothing comes back.
    expect(draftAfterCreate(null, sent, empty)).toBeNull();
  });

  it("is shown without what the board does not take, and says what that is", () => {
    const draft = { ...emptyDraft("normal"), title: "Plan", parent: "task-3", assignee: "impl-9", blockedBy: ["task-1", "task-2"], artifacts: ["plan", "gone"] };
    const board = { takesWork: () => false, onTeam: () => false, waitsOn: (id: string) => id === "task-1", hasArtifact: (slug: string) => slug === "plan" };
    expect(draftOn(draft, board)).toEqual({
      shown: { ...draft, parent: "", assignee: "", blockedBy: ["task-1"], artifacts: ["plan"] },
      gone: { epic: "task-3", assignee: "impl-9", blockedBy: ["task-2"], artifacts: ["gone"] },
    });
    // The epic open again: picked again.
    expect(draftOn(draft, { ...board, takesWork: () => true }).shown.parent).toBe("task-3");
    // Nothing picked is nothing gone.
    expect(draftOn(emptyDraft("normal"), board)).toEqual({ shown: emptyDraft("normal"), gone: { epic: null, assignee: null, blockedBy: [], artifacts: [] } });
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
