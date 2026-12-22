import type { ReactNode } from "react";

/** One row a palette offers, as the caller hands it. */
export interface PaletteItem {
  /** What a pick hands back. */
  value: string;
  /** Its name, shown whole: it wraps, it is never cut. */
  name: string;
  /** Its number, in a column of its own. */
  key?: string;
  /** What else it goes by: a slug. */
  also?: string;
  /** What helps to choose, at its end. */
  aside?: string;
  /** What stands before it (a status ring). */
  leading?: ReactNode;
  /** Chosen already: its check mark. */
  chosen?: boolean;
  /** Its pick is on its way: it takes no second press. */
  busy?: boolean;
}

export interface PaletteSection {
  title: string;
  items: readonly PaletteItem[];
}

/** A line of the windowed list: a section's heading, or a row with its
 * place among the rows (what the arrows count). */
export type PaletteRow =
  | { kind: "section"; key: string; title: string }
  | { kind: "item"; key: string; item: PaletteItem; at: number };

/** The sections as ONE list of headings and rows for the window, a section
 * with no row dropped, each row numbered across every section; and how many
 * rows there are. */
export function paletteRows(sections: readonly PaletteSection[]): { rows: PaletteRow[]; count: number } {
  const rows: PaletteRow[] = [];
  let at = 0;
  for (const section of sections) {
    if (section.items.length === 0) continue;
    rows.push({ kind: "section", key: `section:${section.title}`, title: section.title });
    for (const item of section.items) rows.push({ kind: "item", key: `item:${item.value}`, item, at: at++ });
  }
  return { rows, count: at };
}

/** palette.css in numbers, for the guess below: a row's width inside its
 * padding, what its columns take with the gap after them, a line's height,
 * and a letter's usual width. */
const ROW_WIDTH = 608;
const CHECK_COLUMN = 22;
const LEADING_COLUMN = 22;
const KEY_COLUMN = 76;
const ASIDE_MAX = 260;
const GAP = 8;
const LETTER = 6.6;
const LINE = 18;
const ROW_PADDING = 14;
const HEADING = 28;

/** A heading's and a row's first-paint height — the window's guess,
 * corrected by measurement: a name too long for its column takes as many
 * lines as it needs. */
export function paletteRowHeight(row: PaletteRow): number {
  if (row.kind === "section") return HEADING;
  const { name, key, aside, leading } = row.item;
  const room =
    ROW_WIDTH -
    CHECK_COLUMN -
    (leading ? LEADING_COLUMN : 0) -
    (key ? KEY_COLUMN : 0) -
    (aside ? Math.min(aside.length * LETTER, ASIDE_MAX) + GAP : 0);
  return ROW_PADDING + LINE * Math.max(1, Math.ceil((name.length * LETTER) / room));
}

/** A row's classes: highlighted or not, its pick on its way or not. */
export function paletteItemClassName(active: boolean, busy: boolean): string {
  return ["palette__item", active && "palette__item--active", busy && "palette__item--busy"].filter(Boolean).join(" ");
}

/** The highlight kept on a row that is there — the list narrows under it
 * as the person types. */
export function clampCursor(cursor: number, count: number): number {
  return Math.min(cursor, Math.max(count - 1, 0));
}

/** The row the highlight starts on, for the rows found by `search`. One
 * that goes by that very name is it: "ui" finds "build" too, higher up.
 * Else, with several to choose, the first not chosen: Enter there adds, and
 * takes off nothing nobody pointed at. With one to choose it is the first
 * found, or the one chosen while nothing is searched for; spaces alone are
 * nothing. */
export function firstCursor(sections: readonly PaletteSection[], several: boolean, search: string): number {
  const items = sections.flatMap((section) => section.items);
  const named = search.trim().toLowerCase();
  if (named !== "") {
    const exact = items.findIndex((item) => [item.key, item.name, item.also].some((name) => name?.toLowerCase() === named));
    if (exact >= 0) return exact;
    if (!several) return 0;
  }
  return Math.max(items.findIndex((item) => (item.chosen ?? false) !== several), 0);
}

/** What a press on `item` does: a row whose pick is on its way takes none;
 * with one to choose, the window closes, and the one chosen already asks
 * for nothing. */
export function pressOf(item: PaletteItem, several: boolean): { closes: boolean; picks: boolean } {
  if (item.busy) return { closes: false, picks: false };
  return several ? { closes: false, picks: true } : { closes: true, picks: !item.chosen };
}

/** The foot's line: the keys, and what each does here. With no row there
 * is nothing to walk or press. */
export function paletteKeys(several: boolean, count: number): { keys: string[]; does: string }[] {
  const leave = { keys: ["esc"], does: several ? "done" : "close" };
  if (count === 0) return [{ keys: ["esc"], does: "close" }];
  return [{ keys: ["↑", "↓"], does: "choose" }, { keys: ["↵"], does: several ? "add or remove" : "pick" }, leave];
}
