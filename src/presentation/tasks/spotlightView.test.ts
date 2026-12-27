import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { Match } from "../../ipc/generated/tasks/Match";
import { heldAt } from "./published.test-support";
import { SECTION_ROWS, parentForNew, spotlightView } from "./spotlightView";
import { NO_QUERY } from "./queryView";
import type { DirectValue, TaskAct } from "./taskActs";

// Life 4 at 27: api has the epic task-1 open, task-2 of impl-1, task-3
// cancelled, task-7 and task-8 done; task-6 is web's.
const { board } = heldAt(4, 27);
const TEAMS = [
  { id: "team-1", name: "api" },
  { id: "team-2", name: "web" },
];
const view = (over: Partial<Parameters<typeof spotlightView>[0]> = {}) =>
  spotlightView({ text: "", board, shown: [TEAMS[0]], teams: TEAMS, recent: [], openId: null, acts: [], values: () => [], query: NO_QUERY, people: [], labels: 0, writing: null, answer: null, ...over });
const titled = (id: string): Match => ({ id, number: false, title: [{ text: "the", hit: true }], snippet: null });
const said = (id: string): Match => ({ id, number: false, title: [], snippet: { from: { kind: "comment", n: 2 }, pieces: [{ text: "the", hit: true }] } });
const answer = (text: string, hits: Match[], more = false) => ({ text, answer: { text, matches: { hits, more } } });
/** Each section by its title, with its rows' numbers, or their names. */
const told = ({ sections }: ReturnType<typeof view>) => sections.map(({ title, items }) => [title, ...items.map((row) => row.key ?? row.name)]);
const row = (shown: ReturnType<typeof view>, key: string) => present(shown.sections.flatMap(({ items }) => items).find((one) => (one.key ?? one.name) === key), key);

it("does not point an old hit at a new owner of the number or promise a list match for a palette-only hit", () => {
  const found = view({
    ...answer("the", [{ ...titled("task-2"), uid: "old-owner" }, titled("task-1")]),
    listAnswer: answer("the", []).answer,
  });
  const rows = found.sections.flatMap((section) => section.items);
  expect(rows.map((one) => one.key)).toContain("task-1");
  expect(rows.map((one) => one.key)).not.toContain("task-2");
  expect(rows.some((one) => one.pick.kind === "list")).toBe(false);
});

describe("the spotlight with nothing typed", () => {
  it("offers what is around the open task, then the team's tasks opened last, but those named already and those gone, then what can be created", () => {
    const shown = view({ recent: ["uid-notes", "uid-gone", "uid-translate", "uid-links", "uid-plan"], openId: "task-2" });
    expect(told(shown)).toEqual([
      ["Around task-2", "task-1", "task-4"],
      ["Recent", "task-3"],
      ["This list", "Switch team…", "Show only one agent's tasks…"],
      ["Create", "New task…", "New task under this one…"],
    ]);
    expect(row(shown, "task-1").pick).toEqual({ kind: "open", id: "task-1" });
    // How far its subtasks have come, beside who has it; none for one with none.
    expect([row(shown, "task-1").progress?.count, row(shown, "task-4").progress]).toEqual([expect.stringMatching(/^\d+\/\d+$/), undefined]);
    // What each is to it, in place of who has it.
    expect([row(shown, "task-1").aside, row(shown, "task-4").aside]).toEqual(["parent", "unblocks"]);
    expect([shown.pending, shown.note]).toEqual([false, null]);
  });

  it("shows six around the open task and five opened last beside them, and eight with none open", () => {
    const plan = present(board.tasks["uid-plan"], "task-1");
    const some = (from: number, count: number, epic: string | null) =>
      Array.from({ length: count }, (_, i) => ({ head: { ...plan.head, id: `task-${from + i}`, uid: `uid-${from + i}` }, facts: { ...plan.facts, epic, epicTasks: null } }));
    const [under, apart] = [some(100, 7, "task-1"), some(200, 9, null)];
    const crowded = { ...board, tasks: { "uid-plan": plan, ...Object.fromEntries([...under, ...apart].map((task) => [task.head.uid, task])) } };
    const uids = (tasks: typeof under) => tasks.map((task) => task.head.uid);
    const shown = view({ board: crowded, openId: "task-1", recent: ["uid-plan", ...uids(under.slice(0, 6)), ...uids(apart)] });
    expect(told(shown).slice(0, 2)).toEqual([
      ["Around task-1", ...under.slice(0, 6).map((task) => task.head.id)],
      ["Recent", ...apart.slice(0, 5).map((task) => task.head.id)],
    ]);
    expect(told(view({ board: crowded, recent: uids(apart) }))[0]).toEqual(["Recent", ...apart.slice(0, 8).map((task) => task.head.id)]);
  });

  it("leads from a task to what may be done with it, but from the open one, and back to the text", () => {
    const shown = view({ text: "task-6", recent: ["uid-plan"] });
    expect(row(shown, "task-6").more).toEqual({ kind: "step", open: { task: null, layer: { kind: "found", id: "task-6", layer: null }, back: { text: "task-6", row: "uid-translate" } } });
    expect(row(view({ text: "task-6", openId: "task-6" }), "task-6").more).toBeUndefined();
    expect(row(view(), "New task…").more).toBeUndefined();
  });

  it("names over all teams each task's own, and leaves a new one's to be chosen", () => {
    const shown = view({ shown: TEAMS, recent: ["uid-translate", "uid-plan"] });
    expect([row(shown, "task-6").aside, row(shown, "task-1").aside?.startsWith("api · ")]).toEqual(["web · unassigned", true]);
    expect([row(shown, "Switch team…").aside, row(shown, "New task…").aside]).toEqual(["All teams", undefined]);
    const typed = view({ shown: TEAMS, ...answer("the", [titled("task-6"), titled("task-1")]), text: "the" });
    expect(told(typed)[0]).toEqual(["Tasks of all teams", "task-6", "task-1"]);
    // It goes under the open one, on its team, whatever is on screen.
    expect(row(view({ shown: TEAMS, openId: "task-1" }), "New task under this one…").aside).toBe("task-1");
  });

  it("offers a task under the open one while it takes new work", () => {
    expect([parentForNew(board, "task-1"), parentForNew(board, "task-7"), parentForNew(board, null)]).toEqual(["task-1", null, null]);
    const shown = view({ openId: "task-1" });
    expect(told(shown).pop()).toEqual(["Create", "New task…", "New task under this one…"]);
    expect(row(shown, "New task under this one…")).toMatchObject({ aside: "task-1", pick: { kind: "compose", parent: "task-1", title: "" } });
  });
});

describe("the spotlight over an open task", () => {
  const STATUS: TaskAct = { id: "status", label: "Status…", now: "To do", refusal: null, opens: { kind: "palette", palette: "status" } };
  const TRANSFER: TaskAct = { id: "transfer", label: "Transfer", now: null, refusal: "No other team", opens: { kind: "transfer", team: null } };
  const DONE: DirectValue = { field: "status", value: "done", label: "Status: Done", now: "now To do", refusal: null, whole: true };
  const over = { openId: "task-2", acts: [STATUS, TRANSFER] };

  it("puts what can be changed of it under the tasks to go to, and ends with the list and what can be created", () => {
    const shown = view({ ...over, recent: ["uid-links"], query: { ...NO_QUERY, label: "ui" }, labels: 2 });
    expect(told(shown)).toEqual([
      ["Around task-2", "task-1", "task-4"],
      ["Recent", "task-3"],
      ["Change task-2", "Status…", "Transfer"],
      ["This list", "Switch team…", "Show only one agent's tasks…", "Show only a label…"],
      ["Create", "New task…", "New task under this one…"],
    ]);
    expect(row(shown, "Status…")).toMatchObject({ aside: "To do", pick: { kind: "step", open: { task: "task-2", layer: STATUS.opens, back: { text: "", row: "act:status" } } } });
    expect(row(shown, "Transfer").refusal).toBe("No other team");
    expect(row(shown, "Switch team…")).toMatchObject({ aside: "api", pick: { open: { task: null, layer: { kind: "team" }, back: { text: "", row: "team" } } } });
    expect(row(shown, "Show only a label…").aside).toBe("ui");
    // Even one team has its own filter beside the project.
    expect(told(view({ teams: TEAMS.slice(0, 1) }))[0]).toEqual(["This list", "Switch team…", "Show only one agent's tasks…"]);
  });

  it("puts a value named whole over the tasks, before and after the search answers", () => {
    for (const asked of [{ text: "done" }, answer("done", [titled("task-4")])]) {
      const shown = view({ ...over, ...asked, values: () => [DONE] });
      expect(told(shown)[0]).toEqual(["Set on task-2", "Status: Done"]);
      expect(row(shown, "Status: Done")).toMatchObject({ aside: "now To do", sure: true, pick: { kind: "write", id: "task-2", field: "status", value: "done" } });
    }
  });

  it("finds each team's lead by role and offers distinct filters", () => {
    const people = TEAMS.map(({ id, name }) => ({ role: "lead", name: `lead · ${name}`, teamId: id, aside: "1 open task" }));
    const shown = view({ shown: TEAMS, text: "Lead", people });
    const agents = shown.sections.find(({ title }) => title === "Agent")?.items;
    expect(agents?.map(({ pick }) => pick)).toEqual(TEAMS.map(({ id }) => ({ kind: "only", by: { assignee: { teamId: id, role: "lead" } } })));
  });

  it("offers to show only an agent's tasks once they are named whole, under giving the task to them", () => {
    const impl2 = { role: "impl-2", name: "impl-2", aside: "3 open tasks" };
    const people = [impl2, { role: null, name: "Unassigned", aside: "1 open task" }];
    const give: DirectValue = { field: "assignee", value: "impl-2", label: "Assignee: impl-2", now: "now impl-1", refusal: null, whole: true };
    const shown = view({ ...over, text: "Impl-2", values: () => [give], people });
    expect(told(shown).slice(0, 2)).toEqual([
      ["Set on task-2", "Assignee: impl-2"],
      ["Agent", "Show only impl-2's tasks"],
    ]);
    expect(row(shown, "Show only impl-2's tasks")).toMatchObject({ aside: "3 open tasks", sure: true, pick: { kind: "only", by: { assignee: { role: "impl-2" } } } });
    expect(told(view({ text: "unassigned", people }))[0]).toEqual(["Agent", "Show only unassigned tasks"]);
    // Not by a beginning, nor once it is so.
    expect(told(view({ text: "impl", people })).map(([title]) => title)).toEqual(["Create"]);
    expect(told(view({ text: "impl-2", people, query: { ...NO_QUERY, assignee: { role: "impl-2" } } })).map(([title]) => title)).toEqual(["Create"]);
  });

  it("finds an act by the thing it adds or changes too, from its beginning on", () => {
    const link = (as: "subtask" | "blocker" | "parent", label: string, also: string): TaskAct => ({ id: as, label, also, now: null, refusal: null, opens: { kind: "link", as } });
    const acts = [STATUS, link("parent", "Change parent", "Parent"), link("subtask", "Add a subtask", "Subtask"), link("blocker", "Add a blocker", "Blocker")];
    const found = (text: string) => told(view({ openId: "task-2", acts, text })).flatMap(([title, ...rows]) => (title.startsWith("Change task-2") ? rows : []));
    expect(["blocker", "Blo", "subtask", "sub", "parent", "par"].map(found)).toEqual([["Add a blocker"], ["Add a blocker"], ["Add a subtask"], ["Add a subtask"], ["Change parent"], ["Change parent"]]);
    expect([found("add"), found("change"), found("p"), found("task")]).toEqual([["Add a subtask", "Add a blocker"], ["Change parent"], [], []]);
  });

  it("puts what only begins so under the tasks, and never as what Enter means", () => {
    const shown = view({ ...over, ...answer("st", [titled("task-4"), said("task-9")]), values: () => [{ ...DONE, whole: false }] });
    expect(told(shown).map(([title]) => title)).toEqual(["Tasks of api", "Said in the text", "Change task-2", "This list", "Create"]);
    expect(told(shown)[2]).toEqual(["Change task-2", "Status: Done", "Status…"]);
    expect(row(shown, "Status: Done").sure).toBe(false);
    // The way back is to the text.
    expect(row(shown, "Status…").pick).toMatchObject({ open: { back: { text: "st" } } });
  });
});

describe("the spotlight over a text typed in the wrong layout", () => {
  const STATUS: TaskAct = { id: "status", label: "Status…", now: "To do", refusal: null, opens: { kind: "palette", palette: "status" } };
  const DONE: DirectValue = { field: "status", value: "done", label: "Status: Done", now: "now To do", refusal: null, whole: true };
  const people = [{ role: "impl-1", name: "impl-1", aside: "1 open task" }];
  const over = { openId: "task-2", acts: [STATUS], people, values: (text: string) => (text.toLowerCase() === "done" ? [DONE] : []) };

  it("reads the app's own names by the keys pressed, and says so", () => {
    expect(told(view({ ...over, text: "вщту" }))[0]).toEqual(["Set on task-2 · Read as “done”", "Status: Done"]);
    expect(row(view({ ...over, text: "вщту" }), "Status: Done").sure).toBe(true);
    expect(told(view({ ...over, text: "ыефегы" }))[0]).toEqual(["Change task-2 · Read as “status”", "Status…"]);
    expect(told(view({ ...over, text: "шьзд-1" }))[0]).toEqual(["Agent · Read as “impl-1”", "Show only impl-1's tasks"]);
    expect(told(view({ ...over, text: "ыцшеср" }))[0]).toEqual(["This list · Read as “switch”", "Switch team…"]);
    // What is made of it is as it was typed.
    expect(row(view({ ...over, text: "вщту" }), "New task “вщту”…").pick).toMatchObject({ title: "вщту" });
  });

  it("but not a text that names one as typed, nor tasks", () => {
    expect(told(view({ ...over, text: "done" }))[0]).toEqual(["Set on task-2", "Status: Done"]);
    // "ше" would be "it": no name of the app's, and no task is looked for by it.
    expect(told(view({ ...over, ...answer("ше", []) }))).toEqual([["Create", "New task “ше”…", "New task “ше” under this one…"]]);
    // A number is a task's, and stays one.
    expect(told(view({ ...over, text: "ефыл-2" })).map(([title]) => title)).toEqual(["Create"]);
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
      ["Create", "New task “4”…"],
    ]);
    expect(row(shown, "task-9").under).toEqual({ place: "in comment 2", pieces: [{ text: "the", hit: true }] });
    // As many as the list would show: those of this team.
    expect(row(shown, "Show “4” in the list")).toMatchObject({ aside: "4 tasks", pick: { kind: "list", text: "4" } });
    expect(row(shown, "New task “4”…").pick).toEqual({ kind: "compose", parent: null, title: "4", back: { text: "4", row: "new-task" } });
  });

  it("puts the subtasks of the open task, then of its parent, over the team's, each once and marked as the search found it", () => {
    // task-9 and task-2 are under task-1.
    const pieces = [{ text: present(board.tasks["uid-date"], "task-9").head.title, hit: true }];
    const hits = answer("the", [titled("task-4"), { ...titled("task-9"), title: pieces }, titled("task-1")]);
    const beside = view({ ...hits, openId: "task-2" });
    expect(told(beside).slice(0, 2)).toEqual([
      ["Around task-2", "task-9"],
      ["Tasks of api", "task-4", "task-1"],
    ]);
    expect(row(beside, "task-9")).toMatchObject({ aside: "same parent", marked: pieces });
    expect(row(view({ ...hits, openId: "task-1" }), "task-9").aside).toBe("subtask");
    expect(told(view(hits)).map(([title]) => title)).not.toContain("Around task-2");
    // One named by its number stands as that alone.
    expect(told(view({ ...answer("9", [titled("task-9")]), openId: "task-2" })).slice(0, 2).map(([title]) => title)).toEqual(["Exact match", "This list"]);
  });

  it("over another team's list than the open task's, says the team of what is around it, and keeps it over that list's", () => {
    const web = { shown: [present(TEAMS[1], "web")], openId: "task-2" };
    const beside = view(web);
    expect(told(beside)[0]).toEqual(["Around task-2", "task-1", "task-4"]);
    expect(row(beside, "task-1").aside).toBe("api · parent");
    const typed = view({ ...web, ...answer("the", [titled("task-6"), titled("task-4"), titled("task-9")]) });
    expect(told(typed).slice(0, 3)).toEqual([
      ["Around task-2", "task-9"],
      ["Tasks of web", "task-6"],
      ["Tasks of other teams", "task-4"],
    ]);
    expect(row(typed, "task-9").aside).toBe("api · same parent");
  });

  it("puts the nearer relatives first, and the open before the closed", () => {
    const plan = present(board.tasks["uid-plan"], "task-1");
    const like = (n: number, epic: string, status: typeof plan.head.status = "todo") => ({ head: { ...plan.head, id: `task-${n}`, uid: `uid-${n}`, status }, facts: { ...plan.facts, epic, epicTasks: null } });
    const family = [like(50, "task-1"), like(51, "task-1"), like(52, "task-50", "done"), like(53, "task-50")];
    const held = { ...board, tasks: { "uid-plan": plan, ...Object.fromEntries(family.map((task) => [task.head.uid, task])) } };
    const shown = view({ ...answer("the", ["task-51", "task-52", "task-53"].map(titled)), board: held, openId: "task-50" });
    expect(told(shown)[0]).toEqual(["Around task-50", "task-53", "task-52", "task-51"]);
  });

  it("counts as many as the list will show with its label, and offers it for none", () => {
    const notes = present(board.tasks["uid-notes"], "task-2");
    const labelled = { ...board, tasks: { ...board.tasks, "uid-notes": { ...notes, head: { ...notes.head, labels: ["ui"] } } } };
    const hits = answer("the", [titled("task-2"), titled("task-4")]);
    expect(row(view({ ...hits, board: labelled, query: { ...NO_QUERY, label: "ui" } }), "Show “the” in the list").aside).toBe("1 task with ui");
    expect(row(view({ ...hits, board: labelled, query: { ...NO_QUERY, label: "ui", assignee: { role: "impl-1" } } }), "Show “the” in the list").aside).toBe("1 task of impl-1 with ui");
    expect(told(view({ ...hits, board: labelled, query: { ...NO_QUERY, label: "gone" } })).map(([title]) => title)).not.toContain("This list");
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

  it("keeps all matches available to the virtual list even beyond the recent row limit", () => {
    const [first] = Object.values(board.tasks);
    const many = Array.from({ length: SECTION_ROWS + 3 }, (_, i) => ({ ...present(first, "a task"), head: { ...present(first, "a task").head, id: `task-${100 + i}`, uid: `uid-${100 + i}` } }));
    const crowded = { ...board, tasks: { ...board.tasks, ...Object.fromEntries(many.map((task) => [task.head.uid, task])) } };
    const shown = view({ ...answer("the", many.map((task) => titled(task.head.id)), true), board: crowded });
    expect(shown.sections[0]?.items).toHaveLength(many.length);
    expect(row(shown, "Show “the” in the list").aside).toBe(`${SECTION_ROWS + 3} or more tasks`);
    expect(shown.note).toBe("Only the best matches are shown. Type more to narrow.");
  });

  it("says when nothing was found, and when the search was not answered: creating is still there", () => {
    const none = view(answer("a new thought", []));
    expect(told(none)).toEqual([["Create", "New task “a new thought”…"]]);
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
