import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { taskByKey } from "./boardView";
import { foundActsPick, foundActsPicks, foundPickOf } from "./foundActs";
import { heldAt } from "./published.test-support";
import { taskDetailViewOf } from "./taskDetailView";

// Life 4 at 27: task-2 is api's, held by impl-1; task-6 web's.
const { board } = heldAt(4, 27);
const TEAMS = [
  { id: "team-1", name: "api" },
  { id: "team-2", name: "web" },
];
const links = { canAddBlocker: true, canAddDependant: true, epics: [], admitsTask: false, chainStarts: [] };
const card = (key: string, roster: string[]) =>
  taskDetailViewOf(present(taskByKey(board, key), key), { details: null, links, mentions: null, candidates: {}, refused: null, plan: null }, board, roster, 100_000, { kind: "read", artifacts: [] }, false, TEAMS);
/** The board offers those keys and refuses none. */
const only = (offered: string[]) => ({ offered, refused: [] });
const found = card("task-6", ["lead"]);
const told = (view: ReturnType<typeof foundActsPick>) => view.sections.map(({ title, items }) => [title, ...items.map((row) => row.name)]);

describe("what may be done with a task found", () => {
  it("is to open it and what its card changes, with where each stands", () => {
    const view = foundActsPick(found, {}, null);
    expect([view.label, view.read, view.several]).toEqual(["task-6", true, false]);
    expect(told(view)).toHaveLength(1);
    // It says which task it is: titles are what was searched by.
    expect(told(view)[0][0]).toBe(`task-6 · To do · ${found.title}`);
    expect(told(view)[0].slice(1, 5)).toEqual(["Open", "Status…", "Assignee…", "Priority…"]);
    expect(view.sections[0].items.find((row) => row.name === "Status…")?.aside).toBe("To do");
    expect(foundPickOf(found, "open")).toEqual({ kind: "open" });
    expect(foundPickOf(found, "act:assignee")).toEqual({ kind: "layer", layer: { kind: "palette", palette: "assignee" } });
    expect(foundPickOf(found, "act:gone")).toBeNull();
  });

  it("is to link it with the open task, on the sides the board offers that task for", () => {
    const both = foundActsPick(found, { "blocked-by": only(["task-2", "task-4"]), blocks: only(["task-2"]) }, "task-2");
    expect(told(both)[1]).toEqual(["With the open task-2", "It waits on task-2", "task-2 waits on it"]);
    expect(both.sections[1].items.map((row) => foundPickOf(found, row.value))).toEqual([
      { kind: "link", side: "blocked-by" },
      { kind: "link", side: "blocks" },
    ]);
    expect(told(foundActsPick(found, { "blocked-by": only(["task-4"]), blocks: only(["task-2"]) }, "task-2"))[1]).toEqual(["With the open task-2", "task-2 waits on it"]);
    expect(told(foundActsPick(found, { "blocked-by": only(["task-4"]), blocks: only([]) }, "task-2"))).toHaveLength(1);
  });

  it("is asked of the board on both sides while a task is open to be linked with, and of nothing without one", () => {
    expect([foundActsPicks("task-2"), foundActsPicks(null)]).toEqual([["blocked-by", "blocks"], []]);
  });

  it("holds no rows before the board says what it could be linked to", () => {
    expect(foundActsPick(found, { blocks: only(["task-2"]) }, "task-2").read).toBe(false);
    expect(foundActsPick(found, { "blocked-by": only([]), blocks: only(["task-2"]) }, "task-2").read).toBe(true);
  });
});
