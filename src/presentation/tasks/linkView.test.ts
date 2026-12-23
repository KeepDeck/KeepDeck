import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { Candidates } from "../../ipc/generated/tasks/Candidates";
import type { TaskRefusal } from "../../ipc/generated/tasks/TaskRefusal";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import { NOTHING_MADE, linkViewOf, makingAnswered, makingSent, textAfterMaking, type LinkAsked, type LinkMaking, type LinkView } from "./linkView";
import { boardOf, task } from "./madeBoard.test-support";
import type { Written } from "./actRefusal";

const answer = (offered: number[], refused: Candidates["refused"] = []): Candidates => ({ offered: offered.map((n) => `task-${n}`), refused });
const loop = (n: number): Candidates["refused"][number] => ({ id: `task-${n}`, refusal: { kind: "cyclic-blocker", ids: [`task-${n}`] } });
const open = task(1);
/** The window on task-1 over `others`, everything the board holds. */
const view = (others: TaskView[], over: Partial<LinkAsked> = {}) =>
  linkViewOf({ task: open, as: "subtask", text: "", board: boardOf(over.task ?? open, ...others), answered: answer(others.map((one) => Number(one.head.id.slice(5)))), recent: [], making: NOTHING_MADE, ...over });
const rows = (of: LinkView) => of.sections.flatMap((section) => section.items);
const said = (of: LinkView) => rows(of).map(({ key, name, aside, refusal }) => [key ?? name, refusal ?? aside]);
const sure = (of: LinkView) => rows(of).flatMap((row) => (row.sure ? [row.key ?? row.name] : []));

describe("the window that links a task", () => {
  it("says what the other becomes, and what may be typed", () => {
    const words = (["subtask", "blocker", "parent"] as const).map((as) => {
      const of = view([task(2)], { as });
      return [of.sections[0].title, of.placeholder];
    });
    expect(words).toEqual([
      ["Part of task-1", "Find a task, or type a new title"],
      ["task-1 waits until it is done", "Find a task, or type a new title"],
      ["task-1 becomes part of it", "Find a task"],
    ]);
    expect(view([]).heading).toBe("Link to task-1 as");
  });

  it("offers a closed task a parent alone, and makes nothing for it", () => {
    const closed = view([task(2)], { task: task(1, "done"), as: "subtask", text: "new" });
    expect(closed.kinds.map(({ value, disabled, title }) => [value, disabled, title])).toEqual([
      ["subtask", true, "This task is closed"],
      ["blocker", true, "This task is closed"],
      ["parent", false, undefined],
    ]);
    expect(rows(closed)).toEqual([]);
    expect(view([task(2)]).kinds.some((kind) => kind.disabled)).toBe(false);
  });

  it("puts the tasks opened last first, then those of the same whole piece of work, then the rest as the board has them", () => {
    // Task-1 is under 3, which is under 2; so is 6, by another way.
    const others = [task(2), task(3, "todo", { epic: "task-2" }), task(4), task(5), task(6, "todo", { epic: "task-2" }), task(7)];
    const near = view(others, { task: task(1, "todo", { epic: "task-3" }), as: "blocker", recent: ["uid-7", "uid-1", "uid-5"] });
    expect(rows(near).map((row) => row.key)).toEqual(["task-7", "task-5", "task-2", "task-3", "task-6", "task-4"]);
    // On its own, it is itself the whole piece of work.
    expect(rows(view([task(2), task(3, "todo", { epic: "task-1" }), task(4, "todo", { epic: "task-3" })], { as: "blocker" })).map((row) => row.key)).toEqual(["task-3", "task-4", "task-2"]);
  });

  it("says where a task that would move to it is now, and of any other where it stands", () => {
    const others = [task(2, "review"), task(3, "todo", { epic: "task-2" })];
    expect(said(view(others))).toEqual([["task-2", "Review"], ["task-3", "now under task-2"]]);
    expect(said(view(others, { as: "blocker" }))).toEqual([["task-2", "Review"], ["task-3", "To do"]]);
  });

  it("keeps what cannot be linked for one who looks for it, last and with why: refused by the board, or linked already", () => {
    const others = [task(2), task(3, "todo", { epic: "task-1" }), task(4), task(5)];
    const answered = answer([4], [loop(2)]);
    expect(said(view(others, { answered }))).toEqual([["task-4", "To do"]]);
    expect(said(view(others, { answered, text: "title" }))).toEqual([
      ["task-4", "To do"],
      ["task-3", "Already a subtask"],
      ["task-2", "Their links would go in a circle"],
      ["Create “title”", "new task"],
    ]);
    const because = (refusal: TaskRefusal) => said(view(others, { answered: answer([], [{ id: "task-2", refusal }]), text: "title 2" }))[0];
    expect(because({ kind: "epic-within-task", id: "task-1", task: "task-2" })).toEqual(["task-2", "One is under the other"]);
    expect(because({ kind: "subtask-blocker", ids: ["task-2"] })).toEqual(["task-2", "One is under the other"]);
    expect(because({ kind: "epic-waits-on-task", id: "task-1", task: "task-2", waits: "task-1", blockers: ["task-2"] })).toEqual(["task-2", "Their links would go in a circle"]);
    const waits = task(1, "todo", { blockedBy: ["task-2"], epic: "task-5" });
    expect(said(view(others, { task: waits, as: "blocker", answered: answer([]), text: "title 2" }))[0]).toEqual(["task-2", "Already a blocker"]);
    expect(said(view(others, { task: waits, as: "parent", answered: answer([]), text: "title 5" }))).toEqual([["task-5", "Already its parent"]]);
    // A reason of another kind keeps the board's own words.
    const closed: Candidates["refused"] = [{ id: "task-2", refusal: { kind: "closed-epic", id: "task-2" } }];
    expect(said(view(others, { answered: answer([], closed), text: "title 2" }))[0][1]).toContain("task-2 is closed");
  });

  it("takes a task linked since the board answered for linked", () => {
    const others = [task(2, "todo", { epic: "task-1" }), task(3)];
    expect(said(view(others))).toEqual([["task-3", "To do"]]);
  });

  it("offers no parent first while there is one and nothing is typed, and starts past it", () => {
    const under = task(1, "todo", { epic: "task-2" });
    const parents = view([task(2), task(3)], { task: under, as: "parent", answered: answer([3]) });
    expect(said(parents)).toEqual([["No parent", undefined], ["task-3", "To do"]]);
    expect([rows(parents)[0].pick, sure(parents)]).toEqual([{ kind: "link", as: "parent", to: null }, ["task-3"]]);
    expect(said(view([task(2), task(3)], { task: under, as: "parent", answered: answer([3]), text: "3" }))).toEqual([["task-3", "To do"]]);
    expect(said(view([task(2)], { as: "parent" }))).toEqual([["task-2", "To do"]]);
    expect(said(view([task(2)], { task: under, answered: answer([]) }))).toEqual([]);
  });

  it("makes a task of what is typed as a subtask or a blocker, last, and never a parent", () => {
    const make = (as: LinkAsked["as"], text: string) => rows(view([task(2)], { as, text })).filter((row) => row.makes);
    expect(make("blocker", "  Draft it ")).toMatchObject([{ name: "Create “Draft it”", stays: true, pick: { kind: "make", as: "blocker", title: "Draft it" } }]);
    expect(make("subtask", "title")).toHaveLength(1);
    expect([make("parent", "Draft it"), make("subtask", "  ")]).toEqual([[], []]);
  });

  it("starts on the new task only once nothing found may be linked, nor is a refused one named whole", () => {
    const others = [task(2), task(3, "todo", { epic: "task-1" })];
    const answered = answer([2]);
    expect(sure(view(others, { answered, text: "title 2" }))).toEqual([]);
    expect(sure(view(others, { answered, text: "draft" }))).toEqual(["Create “draft”"]);
    expect(sure(view(others, { answered, text: "tle 3" }))).toEqual(["Create “tle 3”"]);
    expect(sure(view(others, { answered, text: "Title 3" }))).toEqual([]);
    // The board may have one yet.
    expect(sure(view(others, { answered: null, text: "draft" }))).toEqual([]);
  });

  it("makes nothing of the number of a task there is, and says why that one is not offered", () => {
    const others = [task(2, "done"), task(3, "todo", {}, { teamId: "team-2" }), task(4), task(5)];
    const asked = (text: string, as: LinkAsked["as"] = "blocker") => {
      const of = view(others, { as, text, answered: answer([5], [loop(4)]) });
      return [said(of), of.empty, of.note];
    };
    for (const text of ["task-2", " TASK-2 ", "2"]) expect(asked(text)).toEqual([[], "task-2 is closed", null]);
    expect(asked("task-3")).toEqual([[], "task-3 is on another team", null]);
    expect(asked("1", "parent")).toEqual([[], "task-1 is this task", null]);
    // One refused says so itself, and one offered is there.
    expect(asked("4")[0]).toEqual([["task-4", "Their links would go in a circle"]]);
    expect(asked("5")[0]).toEqual([["task-5", "To do"]]);
    // Among others that the number finds too, the foot says it.
    const like = view([...others, task(20)], { as: "blocker", text: "2", answered: answer([20]) });
    expect([said(like), like.note]).toEqual([[["task-20", "To do"]], "task-2 is closed"]);
    // Of one that has its row the foot says nothing: a closed task may go under a closed one.
    const under = view(others, { task: task(1, "done"), as: "parent", text: "2", answered: answer([2]) });
    expect([said(under), under.note]).toEqual([[["task-2", "Done"]], null]);
    // A number no task has is a title like any other, and so is a closed task's.
    expect(said(view(others, { as: "blocker", text: "99", answered: answer([5]) }))).toEqual([["Create “99”", "new task"]]);
    expect(said(view(others, { as: "blocker", text: "Title 2", answered: answer([5]) }))).toEqual([["Create “Title 2”", "new task"]]);
  });

  it("starts on no row where Enter could take one nobody asked for: with No parent alone", () => {
    const under = task(1, "todo", { epic: "task-2" });
    const parents = (offered: number[], text = "") => view([task(2), task(3)], { task: under, as: "parent", answered: answer(offered), text });
    expect([parents([]).rests, sure(parents([]))]).toEqual([true, []]);
    expect([parents([3]).rests, parents([], "x").rests, view([task(2)]).rests]).toEqual([false, false, false]);
  });

  it("says that the board did not answer, and then takes nothing by itself", () => {
    const failed = (text: string) => view([task(2)], { answered: "failed", text });
    const words = "The tasks could not be read. Close this and open it again.";
    expect([failed("").empty, failed("").pending, failed("").rests]).toEqual([words, false, true]);
    expect([said(failed("Draft")), failed("Draft").note, failed("Draft").rests, sure(failed("Draft"))]).toEqual([[["Create “Draft”", "new task"]], words, true, []]);
  });

  it("says that it reads, and then that there is nothing", () => {
    const none = (over: Partial<LinkAsked>) => {
      const of = view([], { as: "parent", ...over });
      return [of.pending, of.empty];
    };
    expect([none({ answered: null }), none({}), none({ text: "x" })]).toEqual([[true, "Loading…"], [false, "No task to choose"], [false, "Nothing found"]]);
  });
});

describe("a task made in the window", () => {
  const sent = makingSent({ uid: "uid-9", as: "subtask", title: "Draft it" });
  const failed = (why: Extract<Written, { ok: false }>["why"]) => makingAnswered(sent, { ok: false, why });
  const unknown = failed({ kind: "unanswered" });
  const after = (making: LinkMaking, text = "Draft it", there: TaskView[] = [], as: LinkAsked["as"] = "subtask") => view([task(2), ...there], { making, text, as, answered: answer([2]) });
  const row = (of: LinkView) => {
    const { busy, refusal } = present(rows(of).find((one) => one.makes), "the row that makes one");
    return [busy ?? false, refusal ?? null];
  };
  const there = [task(9, "todo", { epic: "task-1" }, { title: "Draft it" })];

  it("is one at a time: while it is on its way no other is made", () => {
    expect([row(after(sent)), row(after(sent, "Another")), row(after(NOTHING_MADE))]).toEqual([[true, null], [true, null], [false, null]]);
    expect(after(sent).done).toBeNull();
  });

  it("is told of once the board has it, while nothing else is typed", () => {
    const made = makingAnswered(sent, { ok: true });
    expect([after(made, "").note, after(made).done]).toEqual([null, { uid: "uid-9", title: "Draft it" }]);
    expect(after(made, "", there).note).toBe("Added task-9 · Draft it. Type the next one, or Esc.");
    expect([after(made, "An", there).note, row(after(made, "An", there))]).toEqual([null, [false, null]]);
  });

  it("leaves no row highlighted once its text is gone, until the next is typed, whatever the kind", () => {
    const made = makingAnswered(sent, { ok: true });
    for (const as of ["subtask", "blocker", "parent"] as const) expect([after(made, "", there, as).rests, sure(after(made, "", there, as))]).toEqual([true, []]);
    expect(after(makingAnswered(sent, { ok: true }), "").rests).toBe(true);
    expect([after(made, "Next", there).rests, sure(after(made, "Next", there))]).toEqual([false, ["Create “Next”"]]);
  });

  it("takes its text with it, and none typed since", () => {
    expect([textAfterMaking(" Draft it ", "Draft it"), textAfterMaking("Draft", "Draft it")]).toEqual(["", "Draft"]);
  });

  it("refused, says why and may be asked again", () => {
    const refused = after(failed({ kind: "not-sent" }));
    expect([refused.note, refused.done, row(refused)]).toEqual([expect.stringContaining("nothing was done"), null, [false, null]]);
    expect(after(makingSent({ uid: "uid-10", as: "subtask", title: "x" })).note).toBeNull();
  });

  it("with no answer is not made twice: held for its text till the board shows it", () => {
    expect([row(after(unknown)), after(unknown).note]).toEqual([[false, "It may have been made already"], expect.stringContaining("may have been done")]);
    expect([row(after(unknown, "Another")), row(after(unknown, "Draft it", [], "blocker"))]).toEqual([[false, null], [false, null]]);
    const landed = after(unknown, "Draft it", there);
    expect([landed.done, landed.note, row(landed)]).toEqual([{ uid: "uid-9", title: "Draft it" }, null, [false, null]]);
    expect(after(unknown, "", there).note).toContain("Added task-9");
  });
});
