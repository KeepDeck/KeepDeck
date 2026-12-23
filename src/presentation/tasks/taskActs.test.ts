import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { Links } from "../../ipc/generated/tasks/Links";
import { taskByKey } from "./boardView";
import { heldAt } from "./published.test-support";
import { beginsSo, directValues, taskActs } from "./taskActs";
import { taskDetailViewOf } from "./taskDetailView";

const TEAMS = [
  { id: "team-1", name: "api" },
  { id: "team-2", name: "web" },
];

/** The card of `key` at `(life, version)`, which could be linked to nothing
 * unless `links` say so. */
function card(life: number, version: number, key: string, links: Partial<Links> = {}) {
  const { board } = heldAt(life, version);
  const read = { details: null, links: { canAddDependant: false, chainStarts: [], ...links }, mentions: null, candidates: {}, refused: null, plan: null };
  return taskDetailViewOf(present(taskByKey(board, key), key), read, board, ["lead", "impl-1", "impl-2"], 100_000, { kind: "read", artifacts: [] }, false, TEAMS);
}
const act = (of: Parameters<typeof taskActs>[0], id: string) => present(taskActs(of).find((one) => one.id === id), id);

describe("what can be changed of the open task", () => {
  it("is each field and link with where it stands, and the window the card opens for it", () => {
    // Life 3 at 4: task-1, to do, under the epic task-6.
    const work = card(3, 4, "task-1");
    expect(taskActs(work).map(({ id }) => id)).toEqual(["status", "assignee", "priority", "parent", "label", "subtask", "blocker", "blocks", "artifact", "transfer"]);
    expect(act(work, "status")).toEqual({ id: "status", label: "Status…", now: "To do", refusal: null, opens: { kind: "palette", palette: "status" } });
    expect(act(work, "assignee").now).toBe(work.assignee);
    expect(act(work, "parent")).toEqual({ id: "parent", label: "Change parent", also: "Parent", now: "task-6", refusal: null, opens: { kind: "link", as: "parent" } });
    expect(act(work, "subtask")).toEqual({ id: "subtask", label: "Add a subtask", also: "Subtask", now: "none", refusal: null, opens: { kind: "link", as: "subtask" } });
    expect(act(card(1, 9, "task-2"), "blocker")).toEqual({ id: "blocker", label: "Add a blocker", also: "Blocker", now: "1", refusal: null, opens: { kind: "link", as: "blocker" } });
    expect(act(work, "blocks")).toMatchObject({ label: "Blocks…", now: "none", opens: { kind: "palette", palette: "blocks" } });
    expect(act(work, "transfer").opens).toEqual({ kind: "transfer", team: null });
  });

  it("gives no reason against a link before the board has said what it could be linked to", () => {
    const { board } = heldAt(3, 3);
    const unread = taskDetailViewOf(present(taskByKey(board, "task-1"), "task-1"), { details: null, links: null, mentions: null, candidates: {}, refused: null, plan: null }, board, ["lead"], 100_000, { kind: "read", artifacts: [] }, false, TEAMS);
    expect(act(unread, "blocks").refusal).toBeNull();
  });

  it("says why where nothing could be picked", () => {
    // Life 3 at 10: task-1 is done. It may still be put under another.
    const done = card(3, 10, "task-1");
    expect(["subtask", "blocker", "parent"].map((id) => act(done, id).refusal)).toEqual(["This task is closed", "This task is closed", null]);
    expect(act(card(3, 3, "task-1"), "parent").now).toBe("none");
    expect(act(card(3, 4, "task-1"), "artifact").refusal).toBe("Nothing published in this workspace yet");
    expect(act(card(3, 4, "task-1"), "blocks").refusal).toBe("No task on its team could wait on it");
    expect(act(card(3, 4, "task-1", { canAddDependant: true }), "blocks").refusal).toBeNull();
    // Life 1 at 9: task-2 waits on it.
    expect(act(card(1, 9, "task-1"), "transfer").refusal).toContain("task-2 waits on it");
  });
});

describe("the values a text names", () => {
  const named = (text: string, of = card(3, 4, "task-1")) => directValues(of, text).map(({ field, value, whole }) => [field, value, whole]);

  it("are a status, an assignee or a priority by its whole name, whatever the case", () => {
    expect(directValues(card(3, 4, "task-1"), " Done ")).toEqual([{ field: "status", value: "done", label: "Status: Done", now: "now To do", refusal: null, whole: true }]);
    expect(named("in progress")).toEqual([["status", "in-progress", true]]);
    expect(named("in-progress")).toEqual([["status", "in-progress", true]]);
    expect(named("impl-2")).toEqual([["assignee", "impl-2", true]]);
    expect(named("high")).toEqual([["priority", "high", true]]);
  });

  it("are by their beginning from two letters on, and not whole then", () => {
    expect(named("do")).toEqual([["status", "done", false]]);
    expect(named("d")).toEqual([]);
    expect(named("")).toEqual([]);
    expect([beginsSo("Status…", "st"), beginsSo("Status…", "s"), beginsSo("Status…", "tat")]).toEqual([true, false, false]);
  });

  it("are never the one it has, nor its epic, nor a label", () => {
    expect(named("to do")).toEqual([]);
    expect(named("epic")).toEqual([]);
    expect(named("task-6")).toEqual([]);
    expect(named("docs")).toEqual([]);
  });

  it("say why the board refuses one named whole, and leave it out by its beginning", () => {
    const epic = card(3, 4, "task-6");
    expect(directValues(epic, "done")).toMatchObject([{ whole: true, refusal: "This task still has open work under it — task-1 (to do); close or move it first" }]);
    expect(named("do", epic)).toEqual([]);
  });
});
