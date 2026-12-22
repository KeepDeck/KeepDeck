/**
 * Where the keyboard goes when the person's act takes away what had it, or
 * opens something in its place. It stays on the side where they are: on the
 * list, or in the card. What each act answers is the screen's
 * (`ScreenOutcome.focusOn`); the hook carries it out on the page.
 */
import type { ListItem } from "./listView";
import { hostIn } from "./openRow";

export type FocusTarget =
  /** The row of the task `key`, or the nearest left (`rowToFocus`): of its
   * `hosts` in the list first, where they are told. */
  | { at: "row"; key: string; hosts?: readonly string[] }
  /** The card of the task `id`: its scrolling body. */
  | { at: "card"; id: string }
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

/**
 * The row to focus for `key`: its own while it is in the list `now`, in
 * whatever group. Else the first of its `hosts` there; else, by the list it
 * was `before`, the next one after its place that is still there, else the one
 * before it; null when none is.
 */
export function rowToFocus(before: readonly ListItem[], now: readonly ListItem[], key: string, hosts: readonly string[] = []): string | null {
  const here = new Set(now.flatMap((item) => (item.kind === "row" ? [item.key] : [])));
  if (here.has(key)) return key;
  const host = hostIn(now, hosts);
  if (host !== null) return host;
  const at = before.findIndex((item) => item.key === key);
  if (at < 0) return null;
  const near = [...before.slice(at + 1), ...before.slice(0, at).reverse()];
  return near.find((item) => here.has(item.key))?.key ?? null;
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
