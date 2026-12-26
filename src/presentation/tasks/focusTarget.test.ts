import { describe, expect, it } from "vitest";
import { oldPlaces, rowToFocus, tabAcross, type OldPlaces } from "./focusTarget";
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
  /** The row at `at` with another status. */
  const restated = (at: number) => ({ ...rows[at], line: { ...rows[at].line, status: rows[at].line.status === "cancelled" ? ("todo" as const) : ("cancelled" as const) } });

  it("is its own while it is in the list, whatever group it is in now", () => {
    expect(rowToFocus(all, all, { key: second })).toBe(second);
    expect(rowToFocus(all, [...without(1), rows[1]], { key: second })).toBe(second);
  });

  it("is the next one after its old place, once it is folded, filtered or taken away — and the one before it at the end", () => {
    expect(rowToFocus(all, without(0), { key: first })).toBe(second);
    expect(rowToFocus(all, without(0, 1), { key: first })).toBe(third);
    expect(rowToFocus(all, without(rows.length - 1), { key: last })).toBe(rows[rows.length - 2].key);
  });

  it("is the first of its hosts in the list, where they are told, before any neighbour", () => {
    expect(rowToFocus(all, without(0), { key: first, hosts: ["task-999", third] })).toBe(third);
    expect(rowToFocus(all, without(0), { key: first, hosts: ["task-999"] })).toBe(second);
    expect(rowToFocus(all, all, { key: first, hosts: [third] })).toBe(first);
  });

  describe("for a person who stays where the task was", () => {
    /** The list once the tasks `moved` have another status, drawn over it all. */
    const after = (...moved: number[]) => [...moved.map(restated), ...without(...moved)];
    const to = (now: typeof all, key: string) => rowToFocus(all, now, { key, staysPut: true });

    it("is the row next to its old place once its status took it elsewhere, and its own for any other act", () => {
      expect(to(after(0), first)).toBe(second);
      expect(rowToFocus(all, after(0), { key: first })).toBe(first);
      expect(to(after(rows.length - 1), last)).toBe(rows[rows.length - 2].key);
    });

    it("is its own while it only shifted", () => {
      expect(to(without(0), second)).toBe(second);
      expect(to([...without(1), rows[1]], second)).toBe(second);
      // Another status, and the place it had: in a tree, an only subtask.
      expect(to(all.map((item) => (item.key === second ? restated(1) : item)), second)).toBe(second);
    });

    it("is no row of its own branch, which went with it, while there is another", () => {
      const tree = ([0, 1, 2, 0] as const).map((level, at) => ({ ...rows[at], branch: { level, lead: null } }));
      const [parent, child, deep, other] = tree;
      const moved = { ...restated(0), branch: parent.branch };
      const near = (before: typeof all, now: typeof all) => rowToFocus(before, now, { key: first, staysPut: true });
      expect(near(tree, [other, moved, child, deep])).toBe(other.key);
      expect(near([other, parent, child, deep], [moved, child, deep, other])).toBe(other.key);
      expect(near([all[0], parent, child], [moved, child])).toBe(child.key);
    });

    it("is no neighbour that went elsewhere too, while another stayed", () => {
      expect(to(after(0, 1), first)).toBe(third);
      expect(to(after(...rows.keys()), first)).toBe(second);
      expect(rowToFocus([rows[0]], [all[0], restated(0)], { key: first, staysPut: true })).toBe(first);
    });
  });

  describe("by the list as the task last had its place in it", () => {
    const moved = [restated(0), ...without(0)];
    const list = (items: typeof all, listedAs = "team-1") => ({ items, listedAs });
    const at = (task: string | null, items: typeof all, back = false, listedAs?: string) => ({ seen: list(items, listedAs), task, back });
    const after = (...steps: ReturnType<typeof at>[]) => steps.reduce<OldPlaces>(oldPlaces, { task: null, seen: list(all), left: new Map() });

    it("is the list now, until its status takes it elsewhere or it has no row of its own", () => {
      const fewer = without(2);
      expect(after(at(first, all), at(first, fewer)).seen.items).toBe(fewer);
      expect(after(at(first, fewer), at(first, moved), at(first, [...moved])).seen.items).toBe(fewer);
      expect(after(at(first, fewer), at(first, without(0))).seen.items).toBe(fewer);
      expect(after(at(first, fewer), at(first, [{ ...rows[0], mark: "open now" }, ...without(0)])).seen.items).toBe(fewer);
    });

    it("is the old one for a task come back to, and the one now for one come to anew, in another view, or that did not leave", () => {
      const away = [at(first, all), at(first, moved), at(second, moved)];
      expect(after(...away).seen.items).toBe(moved);
      expect(after(...away, at(first, moved, true)).seen.items).toBe(all);
      expect(after(...away, at(first, moved)).seen.items).toBe(moved);
      expect(after(...away, at(first, moved, true, "tree")).seen.items).toBe(moved);
      expect(after(at(first, all), at(second, all), at(first, moved, true)).seen.items).toBe(moved);
      // Come to anew, its old place is over for a later way back too.
      expect(after(...away, at(first, moved), at(second, moved), at(first, moved, true)).seen.items).toBe(moved);
    });

    it("is over once none is open", () => {
      expect(after(at(first, all), at(first, moved), at(second, moved), at(null, moved), at(first, moved, true)).seen.items).toBe(moved);
      expect(after(at(first, all), at(first, moved), at(null, moved), at(first, moved)).seen.items).toBe(moved);
    });
  });

  it("is none in a list with no rows, or for a task never in it", () => {
    expect(rowToFocus(all, all.filter((item) => item.kind === "head"), { key: first })).toBeNull();
    expect(rowToFocus(all, all, { key: "task-999" })).toBeNull();
  });
});

describe("Tab between the open row and its card", () => {
  it("goes in from the row and back out from the card's edge; every other step is the page's", () => {
    expect([tabAcross("open-row", false), tabAcross("card-edge", true)]).toEqual(["card", "row"]);
    expect([tabAcross("open-row", true), tabAcross("card-edge", false), tabAcross(null, false), tabAcross(null, true)]).toEqual([null, null, null, null]);
  });
});
