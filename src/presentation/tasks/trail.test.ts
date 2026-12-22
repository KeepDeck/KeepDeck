import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { NOTHING_CHOSEN } from "./linksView";
import { heldAt } from "./published.test-support";
import { followed, returnPlace, trailOn, trailTarget, trailViewOf, walked, type Trail, type TrailPlace } from "./trail";

const one = present(heldAt(1, 9).snapshot.tasks[0], "a task");
/** A board of the tasks `ns`: `uid-n` is `task-n`, "Title n". */
const board = (...ns: number[]) => ({
  tasks: Object.fromEntries(ns.map((n) => [`uid-${n}`, { ...one, head: { ...one.head, uid: `uid-${n}`, id: `task-${n}`, title: `Title ${n}` } }])),
});
const placeAt = (row: string): TrailPlace => ({ row, nth: 1, openLines: new Set(["run:a"]) });
/** The trail through the tasks `ns`, each opened from the one before. */
const through = (first: number, ...rest: number[]): Trail => {
  let trail: Trail | null = null;
  let from = first;
  for (const to of rest) {
    trail = followed(trail, `uid-${from}`, placeAt(`comment:${from}`), NOTHING_CHOSEN, `uid-${to}`);
    from = to;
  }
  return present(trail, "a trail");
};

describe("the trail", () => {
  it("is the open task's only while it stands on it", () => {
    const trail = through(1, 2);
    expect(trailOn(trail, "uid-2")).toBe(trail);
    expect([trailOn(trail, "uid-1"), trailOn(trail, null)]).toEqual([null, null]);
    // One that stands elsewhere is not gone on with.
    expect(followed(trail, "uid-5", placeAt("story"), NOTHING_CHOSEN, "uid-6").stops.map((stop) => stop.uid)).toEqual(["uid-5", "uid-6"]);
  });

  it("steps over tasks that are gone, one or several, and over the one on screen", () => {
    const trail = through(1, 2, 3, 4);
    const back = (...ns: number[]) => trailTarget(trail, "back", board(...ns))?.id;
    expect([back(1, 2, 3, 4), back(1, 2, 4), back(1, 4), back(4)]).toEqual(["task-3", "task-2", "task-1", undefined]);
    expect(trailTarget(walked(trail, 0), "forward", board(1, 4))).toEqual({ at: 3, id: "task-4", title: "Title 4" });
    expect(trailTarget(through(1, 2, 1), "back", board(1))).toBeNull();
  });

  it("names both ways and where the card was opened from; leading nowhere, it is no line", () => {
    const trail = through(1, 2);
    expect(trailViewOf(trail, board(1, 2))).toEqual({
      back: { tip: "Back to task-1", disabled: false },
      forward: { tip: "Forward", disabled: true },
      from: "from task-1 · Title 1",
    });
    expect(trailViewOf(walked(trail, 0), board(1, 2))).toEqual({
      back: { tip: "Back", disabled: true },
      forward: { tip: "Forward to task-2", disabled: false },
      from: null,
    });
    expect([trailViewOf(trail, board(2)), trailViewOf(null, board(1))]).toEqual([null, null]);
  });

  it("gives the link a card was left by only on the way back, and its row alone once that task is gone", () => {
    const trail = through(1, 2, 3);
    const all = board(1, 2, 3);
    expect(returnPlace(trail, all)).toBeNull();
    expect(returnPlace(walked(trail, 1), all)).toEqual({ ...placeAt("comment:2"), link: "task-3" });
    expect(returnPlace(walked(trail, 1), board(1, 2))).toMatchObject({ row: "comment:2", link: null });
    // Forward opens the next task at its start.
    expect(returnPlace(walked(walked(trail, 0), 1), all)).toBeNull();
  });
});
