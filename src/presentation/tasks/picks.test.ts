import { describe, expect, it } from "vitest";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import { present } from "@keepdeck/plugin-api/testing";
import { taskByKey, type HeldBoard } from "./boardView";
import { matching } from "../rowSearch";
import { shownRows, type PaletteView } from "./palette";
import { artifactPick, assigneeChoices, assigneePick, blockerPick, closeLabels, parentPick, filterOf, filterPick, labelPick, newTaskTeamPick, priorityPick, statusPick, teamPick, type TypedLabel } from "./picks";
import { EVERY_TEAM, oneTeam } from "./teamOnScreen";
import { PERSON, refusalWords } from "./refusalWords";
import { NOT_NARROWED, matchesQuery } from "./queryView";
import { heldAt } from "./published.test-support";
import { statusRing } from "./taskRowView";

const task = (id: string, assignee: string | null = null, status: TaskStatus = "todo") => ({ id, title: `Title of ${id}`, status, assignee, teamId: "team-1" });
const shape = (view: PaletteView) => view.sections.map((section) => [section.title, section.items.map((row) => row.value)]);

describe("a task's status and priority", () => {
  it("stand first as they are, and a move the board refuses says why", () => {
    const view = statusPick("task-1", "todo", [
      { value: "backlog", label: "Backlog", refusal: null },
      { value: "todo", label: "To do", refusal: null },
      { value: "done", label: "Done", refusal: "open work" },
    ]);
    expect(shape(view)).toEqual([
      ["Now", ["todo"]],
      ["Move to", ["backlog", "done"]],
    ]);
    expect(view.sections.flatMap((section) => section.items.map((row) => [row.chosen, row.refusal]))).toEqual([
      [true, undefined],
      [false, undefined],
      [false, "open work"],
    ]);
    expect(shape(priorityPick("task-1", "low", [{ value: "high", label: "High" }, { value: "low", label: "Low" }]))).toEqual([
      ["Now", ["low"]],
      ["Change to", ["high"]],
    ]);
  });
});

describe("the tasks a blocker link is picked from", () => {
  const none = () => false;

  it("stand as linked, under the same parent, and the rest of the team", () => {
    const view = blockerPick("task-1", "blocked-by", { chosen: [task("task-2")], offered: [task("task-3"), task("task-4")] }, (id) => id === "task-4", "Person");
    expect(shape(view)).toEqual([
      ["Waits on", ["task-2"]],
      ["Under the same parent", ["task-4"]],
      ["The rest of the project", ["task-3"]],
    ]);
    expect(view.sections.map((section) => section.items[0].chosen)).toEqual([true, false, false]);
    expect(view.several).toBe(true);
  });

  it("stand alone under the team's name with nothing before them", () => {
    expect(shape(blockerPick("task-1", "blocks", { chosen: [], offered: [task("task-3")] }, none, "Person"))).toEqual([["Project tasks", ["task-3"]]]);
  });

  it("name each its number, its title and who has it, the ring saying the status", () => {
    const rows = blockerPick("task-1", "blocks", { chosen: [], offered: [task("task-3", "impl-1", "review"), task("task-4")] }, none, "Person").sections[0].items;
    expect(rows[0]).toEqual({ value: "task-3", key: "task-3", name: "Title of task-3", aside: "impl-1 · team-1", ring: statusRing("review"), chosen: false });
    expect(rows[1].aside).toBe("unassigned · team-1");
  });

  it("hold a task once, when the board's answer is older than the link", () => {
    const view = blockerPick("task-1", "blocked-by", { chosen: [task("task-2")], offered: [task("task-2"), task("task-3")] }, none, "Person");
    expect(shape(view)).toEqual([["Waits on", ["task-2"]], ["The rest of the project", ["task-3"]]]);
  });

  it("say what was looked for, and before the board answered that it is read", () => {
    const read = blockerPick("task-1", "blocked-by", { chosen: [], offered: [] }, none, "Person");
    expect(read.empty("telegram")).toContain("No task matches “telegram”");
    expect(read.empty("")).toContain("No task to choose");
    const unread = blockerPick("task-1", "blocked-by", { chosen: [task("task-2")], offered: null }, none, "Person");
    expect([unread.read, unread.empty("x")]).toEqual([false, "Loading…"]);
  });
});

describe("the artifacts a task takes", () => {
  const registry = [{ id: "new", title: "New one" }, { id: "plain", title: "plain" }, { id: "old", title: "Old one" }];

  it("stand as attached, in the task's order, and the workspace's others in the registry's", () => {
    const view = artifactPick("task-1", ["old", "gone"], registry);
    expect(shape(view)).toEqual([["Attached", ["old", "gone"]], ["The workspace's artifacts", ["new", "plain"]]]);
    // Its slug beside its title, and found by it; once where they are one.
    expect(view.sections[1].items.map((row) => [row.name, row.aside, row.also])).toEqual([["New one", "new", "new"], ["plain", undefined, "plain"]]);
    expect(view.sections[0].items[1].name).toBe("gone");
  });

  it("are not read until the registry is", () => {
    expect(artifactPick("task-1", [], null).read).toBe(false);
    expect(artifactPick("task-1", [], registry).empty("zzz")).toBe("No artifact matches “zzz”");
  });
});

/** Life 3 at 4's board, holding `tasks` alone, its queue as given. */
function boardOf(tasks: readonly TaskView[], queue: readonly string[] = []): HeldBoard {
  const { board } = heldAt(3, 4);
  return {
    ...board,
    tasks: Object.fromEntries(tasks.map((one) => [one.head.uid, one])),
    queue,
  };
}

/** The view of life 3 at 4's epic task-6, as another task. */
function viewLike(id: string, head: Partial<TaskView["head"]>): TaskView {
  const epic = present(taskByKey(heldAt(3, 4).board, "task-6"), "task-6");
  return { ...epic, head: { ...epic.head, uid: `uid-${id}`, id, title: `Title of ${id}`, ...head } };
}

describe("the parent a task is put under", () => {
  const epics = [
    viewLike("task-10", { status: "backlog" }),
    viewLike("task-11", { status: "todo" }),
    viewLike("task-12", { status: "in-progress" }),
    viewLike("task-13", { status: "blocked" }),
    viewLike("task-14", { status: "review" }),
    viewLike("task-15", { status: "in-progress" }),
    viewLike("task-16", { status: "done" }),
  ];
  const board = boardOf(epics, ["task-15", "task-12"]);

  it("stands first, chosen, the others by status with the work in hand first, each in the queue's order, and leaving last", () => {
    const view = parentPick("task-1", epics[1], epics, board);
    expect(shape(view)).toEqual([
      ["Now", ["task-11"]],
      ["In progress", ["task-15", "task-12"]],
      ["Review", ["task-14"]],
      ["Blocked", ["task-13"]],
      ["Backlog", ["task-10"]],
      ["Done", ["task-16"]],
      ["Take it out", [""]],
    ]);
    expect(view.sections.flatMap((section) => section.items.filter((row) => row.chosen).map((row) => row.value))).toEqual(["task-11"]);
    expect([view.several, view.placeholder]).toEqual([false, "Find a parent for task-1…"]);
    // How far each has come, at its end: task-6 holds one task, to do.
    expect(view.sections[1].items[0]).toMatchObject({ key: "task-15", name: "Title of task-15", aside: "0 of 1 done · team-1", ring: statusRing("in-progress") });
  });

  it("is left by the words of that row alone: a text that finds no task leaves nothing to press", () => {
    const view = parentPick("task-1", epics[1], epics, board);
    const left = (text: string) => matching(view.sections, text).flatMap((section) => section.items.map((row) => row.value));
    expect(left("no parent")).toEqual([""]);
    expect(left("telegarm")).toEqual([]);
    expect(view.empty("telegarm")).toBe("No task matches “telegarm”");
  });

  it("stands first when it is closed and no longer offered", () => {
    expect(shape(parentPick("task-1", epics[6], epics.slice(0, 1), board))[0]).toEqual(["Now", ["task-16"]]);
  });

  it("is none: that row stands first, chosen, and a text that finds a task hides it", () => {
    const view = parentPick("the new task", null, epics.slice(0, 2), board);
    expect(shape(view)).toEqual([["Now", [""]], ["To do", ["task-11"]], ["Backlog", ["task-10"]]]);
    expect(view.sections[0].items[0]).toMatchObject({ name: "No parent", chosen: true, aside: "the new task stands on its own" });
    expect(matching(view.sections, "task-10").flatMap((section) => section.items.map((row) => row.value))).toEqual(["task-10"]);
  });
});

describe("who a task is given to", () => {
  const team = { id: "team-1", name: "Docs" };
  const board = boardOf([
    viewLike("task-10", { assignee: "impl-1", status: "todo" }),
    viewLike("task-11", { assignee: "impl-1", status: "review" }),
    viewLike("task-12", { assignee: "impl-1", status: "done" }),
    viewLike("task-13", { assignee: "impl-1", status: "todo", teamId: "team-2" }),
    viewLike("task-14", { assignee: "lead", status: "blocked" }),
  ]);
  const rows = (current: string | null) =>
    assigneePick("task-1", current, ["lead", "impl-1", "impl-2"], board, team).sections.map((section) => [section.title, section.items.map((row) => [row.name, row.aside, row.chosen])]);

  it("stands first and chosen, then the roster in its order, each with the team's open work they hold", () => {
    expect(rows("impl-1")).toEqual([
      ["Team Docs", [["impl-1", "2 open tasks", true], ["lead", "1 open task", false], ["impl-2", "nothing open", false]]],
      ["Nobody", [["Unassigned", "whoever takes it", false]]],
    ]);
  });

  it("is told as not on the team once they left it", () => {
    expect(rows("tester-1")[0]).toEqual(["Team Docs", [["tester-1", "not on the team", true], ["lead", "1 open task", false], ["impl-1", "2 open tasks", false], ["impl-2", "nothing open", false]]]);
  });

  it("is nobody: the last row is the one chosen", () => {
    expect(rows(null)[1]).toEqual(["Nobody", [["Unassigned", "whoever takes it", true]]]);
    expect(assigneePick("task-1", null, [], board, team).sections.map((section) => section.title)).toEqual(["Nobody"]);
  });
});

const TEAM_LABELS = [
  { label: "tasks", count: 88 },
  { label: "usage", count: 31 },
  { label: "copy-edit", count: 2 },
  { label: "lane", count: 1 },
];

describe("the labels of a task", () => {
  /** The text typed, answered by the board: `kept`, or refused. */
  const typed = (text: string, kept: string, problem: TypedLabel["problem"] = null): TypedLabel => ({ of: text, kept, problem });
  const NOTHING = typed("", "", { kind: "bad-label", label: "", max: 24 });
  const pick = (on: string[], text: TypedLabel = NOTHING) => labelPick("task-1", on, TEAM_LABELS, 3, text);
  /** What the window shows: each heading with its rows, a chosen one starred. */
  const window = (on: string[], text: TypedLabel) => {
    const view = pick(on, text);
    return shownRows(view.sections, view, text.of)
      .filter((section) => section.items.length > 0)
      .map((section) => [section.title, ...section.items.map((row) => `${row.name}${row.chosen ? "*" : ""}`)]);
  };

  it("are its own, counted against the most it may hold, then the team's others as the board orders them", () => {
    const view = pick(["usage"]);
    expect(shape(view)).toEqual([["On the task · 1 of 3", ["usage"]], ["Labels", ["tasks", "copy-edit", "lane"]]]);
    expect(view.sections[0].items[0]).toMatchObject({ aside: "31", chosen: true });
    // Nothing typed is no text to refuse, though the board would.
    expect([view.several, view.note, view.made]).toEqual([true, null, null]);
  });

  it("say at the most what to do about it, the rows as they stand, and first what is wrong with the text", () => {
    const full = ["tasks", "usage", "lane"];
    expect(pick(full).note).toBe("A task holds 3 labels. Take one off to add another");
    expect(shape(pick(full))[1]).toEqual(["Labels", ["copy-edit"]]);
    const problem = { kind: "bad-label", label: "a/b", max: 24 } as const;
    expect(pick(full, typed("a/b", "a/b", problem)).note).toBe(refusalWords(problem, PERSON));
    expect(window(full, typed("a/b", "a/b", problem))).toEqual([]);
  });

  it("are found in the form the board would keep, and a label once kept is not made again", () => {
    expect(window(["usage"], typed("Copy Edit", "copy-edit"))).toEqual([["Labels", "copy-edit"]]);
    expect(window(["usage"], typed("Usage", "usage"))).toEqual([["On the task · 1 of 3", "usage*"]]);
  });

  it("may be a new one: last under those the text finds, first over those only close to it", () => {
    expect(window(["usage"], typed("Usa", "usa"))).toEqual([["On the task · 1 of 3", "usage*"], ["New", "Create label “usa”"]]);
    expect(window(["usage"], typed("Usage lane", "usage-lane"))).toEqual([["New", "Create label “usage-lane”"], ["Close to it", "usage*", "lane"]]);
    // The text goes as typed.
    expect(pick([], typed("Usage lane", "usage-lane")).made?.row.value).toBe("Usage lane");
  });

  it("say the text they are of, and when nothing is left, what was looked for", () => {
    expect([pick([]).of, pick([], typed("Usage lane", "usage-lane")).of]).toEqual(["", "Usage lane"]);
    expect(pick([], typed(" zzz ", "zzz")).empty("zz")).toBe("No label matches “zzz”");
  });

  it("are close by whole words alone", () => {
    expect(closeLabels("usage-lane-ui", ["usage", "us", "lane-ui", "usage-ui", "ui"])).toEqual(["usage", "lane-ui", "ui"]);
  });
});

describe("what the list is narrowed to", () => {
  // Life 4 at 27: task-2 is impl-1's, and task-5, in the backlog, tester-1's.
  const { board } = heldAt(4, 27);
  const people = assigneeChoices(board, [{ id: "team-1", name: "api" }], () => ["lead", "impl-1"]);
  const NONE = { label: null, assignee: null };

  it("keeps two leads distinct when filtering project work", () => {
    const teams = [{ id: "team-1", name: "api" }, { id: "team-2", name: "web" }];
    const tasks = teams.map(({ id }, index) => viewLike(`task-${index}`, { teamId: id, assignee: "lead" }));
    const choices = assigneeChoices(boardOf(tasks), teams, () => ["lead"]);
    const rows = filterPick(NONE, choices, [], "assignee").sections[0].items;
    for (const [index, task] of tasks.entries()) {
      const by = filterOf(rows[index].value);
      expect(tasks.filter((one) => matchesQuery(one, { ...NOT_NARROWED, ...by }))).toEqual([task]);
    }
  });

  it("is one of the team, one who left it with work open, or nobody", () => {
    expect(people.map(({ role }) => role)).toEqual(["lead", "impl-1", "tester-1", null]);
    expect(people.map(({ aside }) => aside)[0]).toBe("nothing open");
    const without = assigneeChoices(board, [{ id: "team-1", name: "api" }], () => ["lead"]);
    expect(without.map(({ role, name }) => [role, name])).toEqual([["lead", "lead"], ["impl-1", "impl-1"], ["tester-1", "tester-1"], [null, "Unassigned"]]);
    expect(without[1]?.aside).toMatch(/open tasks? · not on the team$/);
    // As many as the assignee's own window says.
    expect(assigneePick("task-9", null, ["lead", "impl-1"], board, { id: "team-1", name: "api" }).sections[0]?.items.map((row) => row.aside)).toEqual(people.slice(0, 2).map(({ aside }) => aside));
  });

  it("has beside nobody as many as the filter shows, a parent among them", () => {
    // Life 3 at 4: task-6, held by nobody, has task-1 under it.
    const { board: held } = heldAt(3, 4);
    const free = Object.values(held.tasks).filter((task) => task.head.teamId === "team-1" && matchesQuery(task, { ...NOT_NARROWED, assignee: { role: null } }));
    expect(free.some((task) => task.facts.epicTasks !== null)).toBe(true);
    expect(assigneeChoices(held, [{ id: "team-1", name: "api" }], () => []).find(({ role }) => role === null)?.aside).toBe(`${free.length} open tasks`);
  });

  it("or a label, how many tasks each has, the one in use first and chosen", () => {
    const view = filterPick({ ...NONE, label: "copy-edit" }, people, TEAM_LABELS, "label");
    expect(shape(view)).toEqual([["Labels", ["label:copy-edit", "label:tasks", "label:usage", "label:lane"]]]);
    expect(view.sections[0].items.map((row) => [row.aside, row.chosen])).toEqual([["2 tasks", true], ["88 tasks", false], ["31 tasks", false], ["1 task", false]]);
    expect(view.several).toBe(false);
  });

  it("is picked among those not set yet, or of the one kind asked for", () => {
    const titles = (...asked: Parameters<typeof filterPick>) => filterPick(...asked).sections.map((section) => section.title);
    expect(titles(NONE, people, TEAM_LABELS, null)).toEqual(["Assignee", "Labels"]);
    expect(titles({ ...NONE, label: "lane" }, people, TEAM_LABELS, null)).toEqual(["Assignee"]);
    expect(titles({ ...NONE, assignee: { role: null } }, people, TEAM_LABELS, null)).toEqual(["Labels"]);
    expect(titles({ ...NONE, assignee: { role: null } }, people, TEAM_LABELS, "assignee")).toEqual(["Assignee"]);
    const rows = filterPick({ ...NONE, assignee: { role: null } }, people, [{ label: "impl-1", count: 1 }], "assignee").sections.flatMap((section) => section.items);
    expect(rows.map((row) => row.chosen)).toEqual([false, false, false, true]);
  });

  it("comes back from its row, a label by a role's name too", () => {
    const rows = filterPick(NONE, people, [{ label: "impl-1", count: 1 }], null).sections.flatMap((section) => section.items);
    expect(rows.map((row) => filterOf(row.value))).toEqual([{ assignee: { role: "lead" } }, { assignee: { role: "impl-1" } }, { assignee: { role: "tester-1" } }, { assignee: { role: null } }, { label: "impl-1" }]);
  });
});

it("offers the current team named No team separately from leaving a new task unassigned", () => {
  const teams = [
    { id: "team-1", name: "api" },
    { id: "team-2", name: "No team" },
    { id: "team-3", name: "web" },
  ];
  const view = newTaskTeamPick("KeepDeck", teams, null, "team-2");
  expect(shape(view)).toEqual([["KeepDeck", ["team-2", "none", "team-1", "team-3"]]]);
  const matches = matching(view.sections, "No team").flatMap((section) => section.items);
  expect(matches.map((row) => [row.value, row.name, row.aside])).toEqual([
    ["team-2", "No team (team-2)", "Current team"],
    ["none", "No team", undefined],
  ]);
  expect(shape(newTaskTeamPick("KeepDeck", teams, null, "gone"))).toEqual([["KeepDeck", ["none", "team-1", "team-2", "team-3"]]]);
});

describe("the team whose board is shown", () => {
  const teams = [
    { id: "team-1", name: "api" },
    { id: "team-2", name: "web" },
    { id: "team-3", name: "docs" },
  ];

  it("stands after all of them and chosen, the rest in the deck's order, each with its card's line", () => {
    // Life 1 at 9: api has two tasks to do, web and docs none.
    const { board } = heldAt(1, 9);
    const web = { ...present(board.teams["team-1"], "api's facts"), counts: { backlog: 0, todo: 0, "in-progress": 0, blocked: 0, review: 0, done: 3, cancelled: 1 } };
    const view = teamPick("KeepDeck", oneTeam("team-2"), teams, { ...board, teams: { ...board.teams, "team-2": web } });
    expect(shape(view)).toEqual([["KeepDeck", ["all", "team-2", "team-1", "team-3", "none"]]]);
    // With history only it says so; with no task, nothing.
    expect(view.sections[0].items.map((row) => [row.name, row.aside, row.chosen])).toEqual([["All teams", "2 open", false], ["web", "3 done", true], ["api", "2 open", false], ["docs", undefined, false], ["No team", undefined, false]]);
    expect(view.several).toBe(false);
  });

  it("is offered by name alone while no board is held", () => {
    expect(teamPick("KeepDeck", oneTeam("team-1"), teams, null).sections[0].items.map((row) => row.aside)).toEqual([undefined, undefined, undefined, undefined, undefined]);
  });

  it("offers all and unassigned with any number of teams", () => {
    const chosen = (of: typeof teams) => teamPick("KeepDeck", EVERY_TEAM, of, null).sections[0].items.map((row) => [row.name, row.chosen]);
    expect(chosen(teams)).toEqual([["All teams", true], ["api", false], ["web", false], ["docs", false], ["No team", false]]);
    expect(chosen(teams.slice(0, 1))).toEqual([["All teams", true], ["api", false], ["No team", false]]);
  });
});
