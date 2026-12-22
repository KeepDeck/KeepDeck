import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { Match } from "../../ipc/generated/tasks/Match";
import { heldAt } from "./published.test-support";
import { SECTION_ROWS, epicForNew, spotlightView } from "./spotlightView";

// Life 4 at 27: api has the epic task-1 open, task-2 of impl-1, task-3
// cancelled, task-7 and task-8 done; task-6 is web's.
const { board } = heldAt(4, 27);
const TEAMS = [
  { id: "team-1", name: "api" },
  { id: "team-2", name: "web" },
];
const view = (over: Partial<Parameters<typeof spotlightView>[0]> = {}) =>
  spotlightView({ text: "", board, teamId: "team-1", teams: TEAMS, recent: [], openId: null, writing: null, answer: null, ...over });
const titled = (id: string): Match => ({ id, number: false, title: [{ text: "the", hit: true }], snippet: null });
const said = (id: string): Match => ({ id, number: false, title: [], snippet: { from: { kind: "comment", n: 2 }, pieces: [{ text: "the", hit: true }] } });
const answer = (text: string, hits: Match[], more = false) => ({ text, answer: { text, matches: { hits, more } } });
/** Each section by its title, with its rows' numbers, or their names. */
const told = ({ sections }: ReturnType<typeof view>) => sections.map(({ title, items }) => [title, ...items.map((row) => row.key ?? row.name)]);
const row = (shown: ReturnType<typeof view>, key: string) => present(shown.sections.flatMap(({ items }) => items).find((one) => (one.key ?? one.name) === key), key);

describe("the spotlight with nothing typed", () => {
  it("offers the tasks opened last, but the one on screen and those gone, then what can be created", () => {
    const shown = view({ recent: ["uid-notes", "uid-gone", "uid-translate", "uid-plan"], openId: "task-2" });
    expect(told(shown)).toEqual([
      ["Recent", "task-6", "task-1"],
      ["Create", "New task…", "New epic…"],
    ]);
    expect([row(shown, "task-6").aside, row(shown, "task-1").pick]).toEqual(["web · unassigned", { kind: "open", id: "task-1" }]);
    expect([shown.pending, shown.note]).toEqual([false, null]);
  });

  it("offers a task in the open epic while it takes new work", () => {
    expect([epicForNew(board, "team-1", "task-1"), epicForNew(board, "team-1", "task-7"), epicForNew(board, "team-1", null)]).toEqual(["task-1", null, null]);
    const shown = view({ openId: "task-1" });
    expect(told(shown)).toEqual([["Create", "New task…", "New task in this epic…", "New epic…"]]);
    expect(row(shown, "New task in this epic…")).toMatchObject({ aside: "task-1", pick: { kind: "compose", as: "task", epic: "task-1", title: "" } });
    expect(row(shown, "New epic…").pick).toEqual({ kind: "compose", as: "epic", epic: null, title: "" });
  });
});

describe("the spotlight over a text", () => {
  it("keeps its sections in one order: number, this team open first, others, said in the text, the list, create", () => {
    const hits = [said("task-9"), titled("task-3"), titled("task-6"), titled("task-2"), { ...titled("task-4"), number: true }];
    const shown = view(answer("4", hits));
    expect(told(shown)).toEqual([
      ["Exact match", "task-4"],
      // The search ranked the cancelled one higher.
      ["Tasks of api", "task-2", "task-3"],
      ["Tasks of other teams", "task-6"],
      ["Said in the text", "task-9"],
      ["This list", "Show “4” in the list"],
      ["Create", "New task “4”…", "New epic “4”…"],
    ]);
    expect(row(shown, "task-9").under).toEqual({ place: "in comment 2", pieces: [{ text: "the", hit: true }] });
    // As many as the list would show: those of this team.
    expect(row(shown, "Show “4” in the list")).toMatchObject({ aside: "4 tasks", pick: { kind: "list", text: "4" } });
    expect(row(shown, "New task “4”…").pick).toEqual({ kind: "compose", as: "task", epic: null, title: "4" });
  });

  it("finds a number at once on the page, whatever team it is of, and only that is sure", () => {
    for (const text of ["6", "task-6", " Task-6 "]) {
      const shown = view({ text });
      expect(told(shown)[0]).toEqual(["Exact match", "task-6"]);
      expect([shown.pending, row(shown, "task-6").sure]).toEqual([true, true]);
    }
    expect(row(view({ text: "6" }), "New task “6”…").sure).toBe(false);
    for (const text of ["99", "task-", "6 tasks"]) expect(told(view({ text }))[0]?.[0]).toBe("Create");
  });

  it("keeps the rows of an older text until this one's come, and does not count them", () => {
    const shown = view({ text: "limits", answer: { text: "lim", matches: { hits: [titled("task-2")], more: false } } });
    expect(told(shown).map(([title]) => title)).toEqual(["Tasks of api", "Create"]);
    expect([shown.pending, shown.note]).toEqual([true, null]);
  });

  it("shows no more of a section than it may, and leaves the rest to the list", () => {
    const [first] = Object.values(board.tasks);
    const many = Array.from({ length: SECTION_ROWS + 3 }, (_, i) => ({ ...present(first, "a task"), head: { ...present(first, "a task").head, id: `task-${100 + i}`, uid: `uid-${100 + i}` } }));
    const crowded = { ...board, tasks: { ...board.tasks, ...Object.fromEntries(many.map((task) => [task.head.uid, task])) } };
    const shown = view({ ...answer("the", many.map((task) => titled(task.head.id)), true), board: crowded });
    expect(shown.sections[0]?.items).toHaveLength(SECTION_ROWS);
    expect(row(shown, "Show “the” in the list").aside).toBe(`${SECTION_ROWS + 3} or more tasks`);
    expect(shown.note).toBe("Only the best matches are shown. Type more to narrow.");
  });

  it("says when nothing was found, and when the search was not answered: creating is still there", () => {
    const none = view(answer("a new thought", []));
    expect(told(none)).toEqual([["Create", "New task “a new thought”…", "New epic “a new thought”…"]]);
    expect(none.note).toBe("No task matches “a new thought”");
    const failed = view({ text: "x", answer: { text: "x", matches: null } });
    expect([failed.pending, failed.note]).toEqual([false, "The search was not answered."]);
  });

  it("offers the task being written in place of a new one", () => {
    const shown = view({ ...answer("bell", []), writing: "Fix the index", openId: "task-1" });
    expect(told(shown)).toEqual([["Create", "Go on with the new task"]]);
    expect(row(shown, "Go on with the new task")).toMatchObject({ aside: "Fix the index", pick: { kind: "goOn" } });
  });
});
