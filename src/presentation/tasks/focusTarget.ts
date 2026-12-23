/**
 * Where the keyboard goes when the person's act takes away what had it, or
 * opens something in its place. It stays on the side where they are: on the
 * list, or in the card. What each act answers is the screen's
 * (`ScreenOutcome.focusOn`); the hook carries it out on the page.
 */
import type { ListItem, ListRow } from "./listView";
import { hostIn } from "./openRow";

export type FocusTarget =
  /** The row of the task `key`, or the nearest left (`rowToFocus`): of its
   * `hosts` in the list first, where they are told. `staysPut`: the person is
   * at its place in the list, not at the task, should the two have parted. */
  | { at: "row"; key: string; hosts?: readonly string[]; staysPut?: true }
  /** The card of the task `id`: its scrolling body. `staysIn`: a field of the
   * card that has the keyboard keeps it. */
  | { at: "card"; id: string; staysIn?: true }
  | { at: "list" }
  /** What opened the window or the confirm that closed. */
  | { at: "opener" }
  /** The name in the list the task just put away was opened by. */
  | { at: "pressed" }
  /** What the list is narrowed by: its chip, or the button that adds one. */
  | { at: "filter" }
  /** The field the list is searched by, its text selected. */
  | { at: "search" }
  /** The new task's form: its title takes the keyboard as it comes up. */
  | { at: "form" };

const rowIn = (items: readonly ListItem[], key: string) => items.find((item): item is ListRow => item.kind === "row" && item.key === key);

/** Whether the task `key` left its place in the list by itself: its status is
 * another than it was `before`, and it stands under another heading, or past
 * a row that kept its own. One that others came or went around only shifted,
 * and in a tree a new status need not move it. */
export function leftItsPlace(before: readonly ListItem[], now: readonly ListItem[], key: string): boolean {
  const [was, is] = [rowIn(before, key), rowIn(now, key)];
  if (was === undefined || is === undefined || was.line.status === is.line.status) return false;
  const [above, over] = [before.slice(0, before.indexOf(was)), now.slice(0, now.indexOf(is))];
  const headingOf = (items: readonly ListItem[]) => items.filter((item) => item.kind !== "row").pop()?.key;
  if (headingOf(above) !== headingOf(over)) return true;
  const statuses = new Map(before.flatMap((item) => (item.kind === "row" ? [[item.key, item.line.status] as const] : [])));
  const kept = new Set(now.flatMap((item) => (item.kind === "row" && statuses.get(item.key) === item.line.status ? [item.key] : [])));
  const passed = (items: readonly ListItem[]) => items.flatMap((item) => (kept.has(item.key) ? [item.key] : []));
  const [then, still] = [passed(above), new Set(passed(over))];
  return then.length !== still.size || then.some((one) => !still.has(one));
}

/** The list `items`, known by `listedAs`, as it was drawn at some time. */
interface ListSeen {
  items: readonly ListItem[];
  listedAs: string | null;
}

/** Where to look for the nearest row once a task is gone from its place. */
export interface OldPlaces {
  /** The task open over the list, or under the form opened over its card. */
  task: string | null;
  /** The list as that task last had its place in it. */
  seen: ListSeen;
  /** The same of each task that had left its place when the person went from
   * its card to another: for the way back to it. */
  left: ReadonlyMap<string, ListSeen>;
}

/** The old places once the list is drawn as `seen` with `task` open over it,
 * come to by the way back or not (`back`). A task has the place it was last
 * at before its status took it elsewhere, for as long as the person is at it
 * or comes back to it; come to anew, the place it has now. With none open it
 * is all over. */
export function oldPlaces(old: OldPlaces, { seen, task, back }: { seen: ListSeen; task: string | null; back: boolean }): OldPlaces {
  if (task === null) return { task, seen, left: new Map() };
  const stands = (key: string) => {
    const row = rowIn(seen.items, key);
    return row !== undefined && row.mark === null;
  };
  const gone = (from: ListSeen, key: string) => !stands(key) || (from.listedAs === seen.listedAs && leftItsPlace(from.items, seen.items, key));
  if (old.task === task) return { ...old, seen: gone(old.seen, task) ? old.seen : seen };
  const left = new Map(old.left);
  if (old.task !== null && gone(old.seen, old.task)) left.set(old.task, old.seen);
  const before = back ? left.get(task) : undefined;
  left.delete(task);
  if (before !== undefined && gone(before, task)) return { task, seen: before, left };
  return { task, seen: stands(task) ? seen : old.seen, left };
}

/** How many items of a tree right after the one at `at` are under it: they go
 * where it goes. None in a list by status. */
function branchAfter(items: readonly ListItem[], at: number): number {
  const levelOf = (item: ListItem) => (item.kind === "row" ? item.branch?.level : item.kind === "closed" ? item.level : undefined) ?? 0;
  const under = items.slice(at + 1).findIndex((item) => levelOf(item) <= levelOf(items[at]));
  return under < 0 ? items.length - at - 1 : under;
}

/**
 * The row to focus for `target`: its own while it is in the list `now`, in
 * whatever group — unless the person `staysPut` and it left its place. Else
 * the first of its `hosts` there; else, by the list it was `before`, the next
 * one after its place that is still there, else the one before it: of those
 * not under it and that left no place themselves, when there is one. Null when
 * none is.
 */
export function rowToFocus(before: readonly ListItem[], now: readonly ListItem[], { key, hosts = [], staysPut }: Omit<Extract<FocusTarget, { at: "row" }>, "at">): string | null {
  const own = rowIn(now, key) !== undefined;
  if (own && !(staysPut && leftItsPlace(before, now, key))) return key;
  const host = hostIn(now, hosts);
  if (host !== null) return host;
  const at = before.findIndex((item) => item.key === key);
  if (at < 0) return null;
  const here = new Set(now.flatMap((item) => (item.kind === "row" ? [item.key] : [])));
  const past = at + 1 + branchAfter(before, at);
  const near = [...before.slice(past), ...before.slice(0, at).reverse(), ...before.slice(at + 1, past)].filter((item) => here.has(item.key));
  const next = near.find((item) => !leftItsPlace(before, now, item.key)) ?? near[0];
  // Alone in the list, it is its own next.
  return next?.key ?? (own ? key : null);
}

/** A place Tab does not leave by the page's own order: the open task's row,
 * and the card's edge — its body, where Tab came in, and its first control. */
export type TabEdge = "open-row" | "card-edge";

/** Where Tab goes from there, `back` with Shift: from the open row into its
 * card and out again, past the rows and the head between them. Null leaves
 * the step to the page. */
export function tabAcross(from: TabEdge | null, back: boolean): "card" | "row" | null {
  if (from === "open-row") return back ? null : "card";
  if (from === "card-edge") return back ? "row" : null;
  return null;
}
