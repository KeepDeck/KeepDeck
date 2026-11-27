import { describe, expect, it } from "vitest";
import { heard } from "../../ipc/generated/tasks/feedExamples";
import type { Delta } from "../../ipc/generated/tasks/Delta";
import type { Published } from "../../ipc/generated/tasks/Published";
import { announcementsOf } from "./announcements";
import { heldAt } from "./published.test-support";

const names = (teamId: string) => (teamId === "team-1" ? "api" : "web");
type DeltaMessage = Extract<Published, { kind: "delta" }>;
const deltaAt = (life: number, to: number): DeltaMessage => {
  const found = heard.find((message) => message.kind === "delta" && message.life === life && message.to === to);
  if (found?.kind !== "delta") throw new Error(`no Delta of life ${life} to ${to}`);
  return found;
};
/** What a Delta announces, on the board it carried the page to. */
const said = (delta: Delta) => announcementsOf({ kind: "delta", ws: "ws-1", delta }, heldAt(delta.life, delta.to).board, names);

describe("the board's announcements", () => {
  it("say each move along the ladder, whoever made it, in one slot per task", () => {
    // Life 3: task-1 walked to in progress, review, then done.
    const moves = [6, 8, 10].map((to) => said(deltaAt(3, to)));
    expect(moves.map((announced) => announced.map((one) => one.words.title))).toEqual([["task-1 started"], ["task-1 is ready for review"], ["task-1 accepted"]]);
    expect(new Set(moves.flat().map((one) => one.slot))).toEqual(new Set(["uid-1"]));
    expect(moves.flat().map((one) => one.taskId)).toEqual(["task-1", "task-1", "task-1"]);
  });

  it("leave out a task the person made, and say one an agent made", () => {
    // Life 1, 1 to 2: the person made task-1.
    const made = deltaAt(1, 2);
    expect(said(made)).toEqual([]);
    const byAgent = { ...made, born: made.born.map((task) => ({ ...task, head: { ...task.head, author: "impl-1" } })) };
    expect(said(byAgent).map((one) => one.words.title)).toEqual(["impl-1 put a task on api's board"]);
  });

  it("say a task an agent handed to another team, and leave out one the person handed", () => {
    const delta = deltaAt(3, 4);
    const handed = (from: string): Delta => ({
      ...delta,
      log: [{ task: "uid-1", from: 0, entries: [{ at: 1, from, field: "transferred", was: "api", now: "web" }] }],
    });
    expect(said(handed("lead")).map((one) => one.words.title)).toEqual(["lead moved task-1 from api to web"]);
    expect(said(handed("user"))).toEqual([]);
  });

  it("say a change withdrawn, what it was about and why", () => {
    const withdrawn = heard.find((message) => message.kind === "withdrawn");
    if (withdrawn?.kind !== "withdrawn") throw new Error("the lives withdraw a change");
    const announced = announcementsOf({ kind: "withdrawn", ws: "ws-1", life: withdrawn.life, notices: withdrawn.notices }, null, names);
    expect(announced).toEqual([
      {
        slot: "withdrawn:2:1",
        taskId: "task-2",
        words: { title: "A change to task-2 was withdrawn", body: "no such task: task-2", severity: "warning" },
      },
    ]);
  });

  it("say nothing of a Board, a life gone, or a Delta with no board to read it on", () => {
    const board = heard.find((message) => message.kind === "board");
    if (board?.kind !== "board") throw new Error("a Board among the lives");
    const view = { ws: "ws-1", life: board.life, version: board.version, stage: { kind: "loading" as const } };
    expect(announcementsOf({ kind: "board", ws: "ws-1", view }, null, names)).toEqual([]);
    expect(announcementsOf({ kind: "gone", ws: "ws-1", life: 1 }, null, names)).toEqual([]);
    expect(announcementsOf({ kind: "delta", ws: "ws-1", delta: deltaAt(3, 6) }, null, names)).toEqual([]);
  });
});
