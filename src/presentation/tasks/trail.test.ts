import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { NOTHING_CHOSEN } from "./linksView";
import { heldAt } from "./published.test-support";
import { NO_QUERY } from "./queryView";
import { opened, returnPlace, trailTarget, trailViewOf, walked, type TaskPlace, type Trail } from "./trail";

const one = present(heldAt(1, 9).snapshot.tasks[0], "a task");
/** A board of the tasks `ns`: `uid-n` is `task-n`, "Title n". */
const board = (...ns: number[]) => ({
  tasks: Object.fromEntries(ns.map((n) => [`uid-${n}`, { ...one, head: { ...one.head, uid: `uid-${n}`, id: `task-${n}`, title: `Title ${n}` } }])),
});
/** The trail after each of `ways`: a task opened, stepped to by the walk
 * ("2>"), or none open (null). */
const after = (from: Trail | null, ...ways: (number | string | null)[]): Trail =>
  present(
    ways.reduce<Trail | null>((trail, way) => opened(trail, way === null ? null : `uid-${parseInt(String(way), 10)}`, String(way).endsWith(">")), from),
    "a trail",
  );
const through = (...ways: (number | string | null)[]) => after(null, ...ways);
/** Its stops by number, the one it stands on starred. */
const said = (trail: Trail) => trail.stops.map(({ uid }, at) => `${uid.slice(4)}${at === trail.at ? "*" : ""}`).join(" ");

describe("the trail", () => {
  it("grows by each task opened, and is the same while its task stays on screen", () => {
    expect(opened(null, null, false)).toBeNull();
    const trail = through(1, 2, 1);
    expect(said(trail)).toBe("1 2 1*");
    expect(after(trail, 1)).toBe(trail);
    expect(after(trail, "1>")).toBe(trail);
  });

  it("makes one stop of a walk through the list: the task it ended on", () => {
    expect(said(through(1, "2>", "3>", "4>"))).toBe("1 4*");
    // Nothing was open: the walk is the first stop.
    expect(said(through("1>", "2>"))).toBe("2*");
    expect(said(through(1, "2>", "3>", 5, "6>"))).toBe("1 3 5 6*");
    // Back where it began, it is no stop of its own.
    expect(said(through(1, "2>", "1>"))).toBe("1*");
    expect(said(through(1, "2>", "1>", "2>"))).toBe("1 2*");
  });

  it("keeps the task closed as the last stop: another opened is a step on from it, by the walk too", () => {
    const closed = through(1, "2>", null);
    expect(said(closed)).toBe("1 2*");
    expect(after(closed, null)).toBe(closed);
    expect(said(after(closed, 3))).toBe("1 2 3*");
    expect(said(after(closed, "3>"))).toBe("1 2 3*");
    expect(said(after(closed, 2))).toBe("1 2*");
  });

  it("walked back, keeps what is ahead until something new is opened; a step from there is new too", () => {
    const back = walked(through(1, "2>", 3), 1);
    expect(said(back)).toBe("1 2* 3");
    expect(said(after(back, 2))).toBe("1 2* 3");
    expect(said(after(back, 4))).toBe("1 2 4*");
    expect(said(after(back, "4>"))).toBe("1 2 4*");
  });

  it("steps over tasks that are gone, one or several, and over the one on screen", () => {
    const trail = through(1, 2, 3, 4);
    const back = (...ns: number[]) => trailTarget(trail, "back", board(...ns))?.id;
    expect([back(1, 2, 3, 4), back(1, 2, 4), back(1, 4), back(4)]).toEqual(["task-3", "task-2", "task-1", undefined]);
    expect(trailTarget(walked(trail, 0), "forward", board(1, 4))).toEqual({ at: 3, id: "task-4", uid: "uid-4", title: "Title 4" });
    expect(trailTarget(through(1, 2, 1), "back", board(1))).toBeNull();
  });

  it("names the task each arrow leads to; leading nowhere, it is there and greyed", () => {
    const none = { back: { tip: "Back", disabled: true }, forward: { tip: "Forward", disabled: true } };
    expect(trailViewOf(through(1, 2), board(1, 2))).toEqual({ ...none, back: { tip: "Back to task-1 · Title 1", disabled: false } });
    expect(trailViewOf(walked(through(1, 2), 0), board(1, 2))).toEqual({ ...none, forward: { tip: "Forward to task-2 · Title 2", disabled: false } });
    expect([trailViewOf(through(1, 2), board(2)), trailViewOf(null, board(1))]).toEqual([none, none]);
  });
});

describe("where a task is come back to", () => {
  const at = { key: "task-1", by: 3, group: "head", top: 90 };
  const card = { at, openLines: new Set<string>(), wholePath: false, links: NOTHING_CHOSEN, pressed: null };
  const left: TaskPlace = { card, list: { at, key: "team-1", query: { ...NO_QUERY, label: "ui" } }, mentions: null };

  it("is its card and its list as they were left", () => {
    expect(returnPlace(left, "team-1", { ...NO_QUERY, label: "ui" })).toEqual({ card, list: at });
    expect(returnPlace(null, "team-1", NO_QUERY)).toEqual({ card: null, list: null });
  });

  it("is the card alone under another list, or one narrowed otherwise since", () => {
    for (const [key, label] of [["team-2", "ui"], ["team-1", null], ["team-1", "docs"]] as const) {
      expect(returnPlace(left, key, { ...NO_QUERY, label })).toEqual({ card, list: null });
    }
  });
});
