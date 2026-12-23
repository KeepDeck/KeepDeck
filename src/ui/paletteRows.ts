import type { ReactNode } from "react";

/** One row a palette offers. The caller's own may hold more, and a press
 * hands it back whole. */
export interface PaletteItem {
  /** What it is known by while others come and go around it. */
  value: string;
  /** Its name, shown whole: it wraps, it is never cut. */
  name: string;
  /** Its number, in a column of its own. */
  key?: string;
  /** What else it goes by: a slug. */
  also?: string;
  /** What helps to choose, at its end. */
  aside?: string;
  /** How far it has come, drawn before what stands at its end. */
  gauge?: ReactNode;
  /** What stands before it (a status ring). */
  leading?: ReactNode;
  /** Chosen already: its check mark. */
  chosen?: boolean;
  /** Its pick is on its way: it takes no second press. */
  busy?: boolean;
  /** Its name as it is drawn, with what was found in it marked. */
  shown?: ReactNode;
  /** A line under its name: where else it was found. */
  under?: ReactNode;
  /** It is what the text asks for, whatever rows are still on their way:
   * the highlight starts on it. */
  sure?: boolean;
  /** What Tab on it leads to, in the word the foot says ("actions"); none,
   * and Tab does nothing on it. */
  tabDoes?: string;
  /** Why it cannot be picked now, said under it; a press does nothing. */
  refusal?: string;
  /** With one to choose too, the window stays after a press on it: another
   * like it may come next. */
  stays?: boolean;
}

export interface PaletteSection<Item extends PaletteItem = PaletteItem> {
  title: string;
  items: readonly Item[];
}

/** A line of the windowed list: a section's heading, or a row with its
 * place among the rows (what the arrows count). */
export type PaletteRow<Item extends PaletteItem = PaletteItem> =
  | { kind: "section"; key: string; title: string }
  | { kind: "item"; key: string; item: Item; at: number };

/** The sections as ONE list of headings and rows for the window, a section
 * with no row dropped, each row numbered across every section; and how many
 * rows there are. */
export function paletteRows<Item extends PaletteItem>(sections: readonly PaletteSection<Item>[]): { rows: PaletteRow<Item>[]; count: number } {
  const rows: PaletteRow<Item>[] = [];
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
const HEADING = 26;

/** A heading's and a row's first-paint height — the window's guess,
 * corrected by measurement: a name too long for its column takes as many
 * lines as it needs. */
export function paletteRowHeight(row: PaletteRow): number {
  if (row.kind === "section") return HEADING;
  const { name, key, aside, leading, under, refusal } = row.item;
  const room =
    ROW_WIDTH -
    CHECK_COLUMN -
    (leading ? LEADING_COLUMN : 0) -
    (key ? KEY_COLUMN : 0) -
    (aside ? Math.min(aside.length * LETTER, ASIDE_MAX) + GAP : 0);
  return ROW_PADDING + LINE * (Math.max(1, linesOf(name, room)) + (under ? 1 : 0) + linesOf(refusal ?? "", room));
}

const linesOf = (text: string, room: number) => Math.ceil((text.length * LETTER) / room);

/** A row's classes: highlighted or not, its pick on its way or not, or
 * refused. */
export function paletteItemClassName(active: boolean, { busy, refusal }: Pick<PaletteItem, "busy" | "refusal">): string {
  return ["palette__item", active && "palette__item--active", busy && "palette__item--busy", refusal !== undefined && "palette__item--refused"].filter(Boolean).join(" ");
}

/** Where the row the highlight is on, `held`, stands now: rows that come
 * over it do not take it off. Null once it is gone, and for none. */
export function heldAt(rows: readonly PaletteRow[], held: string | null): number | null {
  const row = held === null ? undefined : rows.find((one) => one.kind === "item" && one.item.value === held);
  return row?.kind === "item" ? row.at : null;
}

/** What is on its way of the text's rows: all of them, those shown being an
 * older text's; or some, which may come over the first. */
export type Waiting = "all" | "first" | null;

/** Whether a press on `item` counts now. With rows still to come over it,
 * the first one is not what Enter was meant for, unless it is surely that; a
 * row the person `pointed` at is. */
export function takesPress(item: PaletteItem, waiting: Waiting, pointed: boolean): boolean {
  if (waiting === "all") return false;
  return waiting === null || pointed || (item.sure ?? false);
}

/** The row the highlight starts on, for the rows found by `search`: the one
 * that is surely it. Else one of that very name or number: "ui" finds
 * "build" too, higher up. Else one that also goes by it. Else, with several to choose, the first not chosen:
 * Enter there adds, and takes off nothing nobody pointed at. With one to
 * choose it is the first found, or the one chosen while nothing is searched
 * for; spaces alone are nothing. */
export function firstCursor(sections: readonly PaletteSection[], several: boolean, search: string): number {
  const items = sections.flatMap((section) => section.items);
  const named = search.trim().toLowerCase();
  const sure = items.findIndex((item) => item.sure);
  if (sure >= 0) return sure;
  if (named !== "") {
    const isIt = (name: string | undefined) => name?.toLowerCase() === named;
    const own = items.findIndex((item) => isIt(item.key) || isIt(item.name));
    if (own >= 0) return own;
    const also = items.findIndex((item) => isIt(item.also));
    if (also >= 0) return also;
    if (!several) return 0;
  }
  return Math.max(items.findIndex((item) => (item.chosen ?? false) !== several), 0);
}

/** What a press on `item` does: a row whose pick is on its way, or that is
 * refused, takes none; with one to choose, the window closes, unless the row
 * keeps it, and the one chosen already asks for nothing. */
export function pressOf(item: PaletteItem, several: boolean): { closes: boolean; picks: boolean } {
  if (item.busy || item.refusal !== undefined) return { closes: false, picks: false };
  return several || item.stays ? { closes: false, picks: true } : { closes: true, picks: !item.chosen };
}

/** The foot's line: the keys, and what each does here, Tab as the row
 * highlighted says. With no row there is nothing to walk or press. */
export function paletteKeys(several: boolean, count: number, back: boolean, tabDoes: string | null): { keys: string[]; does: string }[] {
  const leave = [...(back ? [{ keys: ["tab", "⌫"], does: "back" }] : []), { keys: ["esc"], does: several && count > 0 ? "done" : "close" }];
  if (count === 0) return leave;
  return [{ keys: ["↑", "↓"], does: "choose" }, { keys: ["↵"], does: several ? "add or remove" : "pick" }, ...(tabDoes === null ? [] : [{ keys: ["tab"], does: tabDoes }]), ...leave];
}
