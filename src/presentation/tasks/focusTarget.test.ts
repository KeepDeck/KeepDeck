import { describe, expect, it } from "vitest";
import { rowToFocus, tabAcross } from "./focusTarget";
import { listViewOf } from "./listView";
import { NOT_NARROWED } from "./queryView";
import { teamAt } from "./published.test-support";

describe("the row the keyboard goes back to", () => {
  // The rows of a real list, in the order drawn, cut as each case needs.
  const { board, tasks } = teamAt(4, 27);
  const all = listViewOf(tasks, board, [{ id: "team-1", name: "api" }], 0, NOT_NARROWED, new Set(), null);
  const rows = all.filter((item) => item.kind === "row");
  const without = (...gone: number[]) => all.filter((item) => !gone.some((at) => rows[at].key === item.key));
  const [first, second, third] = rows.map((row) => row.key);
  const last = rows[rows.length - 1].key;

  it("is its own while it is in the list, whatever group it is in now", () => {
    expect(rowToFocus(all, all, second)).toBe(second);
    expect(rowToFocus(all, [...without(1), rows[1]], second)).toBe(second);
  });

  it("is the next one after its old place, once it is folded, filtered or taken away — and the one before it at the end", () => {
    expect(rowToFocus(all, without(0), first)).toBe(second);
    expect(rowToFocus(all, without(0, 1), first)).toBe(third);
    expect(rowToFocus(all, without(rows.length - 1), last)).toBe(rows[rows.length - 2].key);
  });

  it("is the first of its hosts in the list, where they are told, before any neighbour", () => {
    expect(rowToFocus(all, without(0), first, ["task-999", third])).toBe(third);
    expect(rowToFocus(all, without(0), first, ["task-999"])).toBe(second);
    expect(rowToFocus(all, all, first, [third])).toBe(first);
  });

  it("is none in a list with no rows, or for a task never in it", () => {
    expect(rowToFocus(all, all.filter((item) => item.kind === "head"), first)).toBeNull();
    expect(rowToFocus(all, all, "task-999")).toBeNull();
  });
});

describe("Tab between the open row and its card", () => {
  it("goes in from the row and back out from the card's edge; every other step is the page's", () => {
    expect([tabAcross("open-row", false), tabAcross("card-edge", true)]).toEqual(["card", "row"]);
    expect([tabAcross("open-row", true), tabAcross("card-edge", false), tabAcross(null, false), tabAcross(null, true)]).toEqual([null, null, null, null]);
  });
});
