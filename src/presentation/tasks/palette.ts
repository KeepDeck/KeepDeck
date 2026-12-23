/**
 * What a pick's window shows, over the rows it is offered (`picks.ts`): the
 * row a typed text makes beside those it leaves (`rowSearch`), and which
 * stand while the window is open. Rules over rows, with no word of what is
 * picked.
 */
import type { StatusRingProps } from "@keepdeck/ui-kit/StatusRing";
import { matching, readAgain, rowCount, type RowSection } from "../rowSearch";

/** One row a palette offers. */
export interface PaletteRowView {
  /** What a pick of it hands back. */
  value: string;
  /** Its name, shown whole. */
  name: string;
  /** Its number, in a column of its own. */
  key?: string;
  /** What helps to choose, at the row's end. Never searched: a word there
   * tells of many rows alike. */
  aside?: string;
  /** What else it is found by, though the row does not show it as its own. */
  also?: string;
  /** Chosen, as the board says it. */
  chosen?: boolean;
  /** The status ring before it. */
  ring?: StatusRingProps;
  /** The role whose agent's dot stands before it; null leaves the dot's
   * place empty, among rows that have one. */
  agent?: string | null;
  /** It makes what it names: a plus before it. */
  makes?: true;
  /** Why it cannot be picked now. */
  refusal?: string;
  /** It is surely what was typed: the highlight starts on it. */
  sure?: true;
}

export interface PaletteSectionView extends RowSection<PaletteRowView> {
  /** What it is known by while its title changes: one that counts. */
  id?: string;
}

/** What a typed text would make, for a pick that can make one. */
export interface MadeView {
  /** The heading over the row that makes it. */
  title: string;
  row: PaletteRowView;
  /** What the board would keep it as: a row of this value is it already. */
  as: string;
  /** The rows that come near it, by value, and their heading. */
  near: { title: string; values: readonly string[] };
}

/** One palette, as the component maps it. */
export interface PaletteView {
  label: string;
  /** The prompt that says what is picked. */
  placeholder: string;
  /** What it says when no row is left under `text`. */
  empty(text: string): string;
  /** Whether what it offers was read: the window keeps the rows it was
   * first read with (`heldRows`). */
  read: boolean;
  sections: readonly PaletteSectionView[];
  /** Several at once: a press adds or takes off, and the window stays. */
  several: boolean;
  /** The text the view is of, for one that waits on an answer about it: the
   * field may be ahead of it, and then nothing is picked. */
  of?: string;
  /** What the rows are searched by, when not the text as typed. */
  search?: string;
  /** Its rows are names the app itself knows: a text that finds none of them
   * is read by the other keyboard layout too. */
  names?: true;
  /** What the text would make; null while it makes nothing. */
  made?: MadeView | null;
  /** What the foot says while no press was refused. */
  note?: string | null;
}

/**
 * What the window shows of its `rows` under `text`: those it leaves — of
 * names, when there is none, those it leaves by the other layout — and the
 * row that makes what was typed, unless it is there already. That row is the
 * last. With none left it is the FIRST, over the rows that come near it, or
 * that the other layout finds and does not name whole: the cursor starts on
 * the first, and Enter must not press a row that is only near what was
 * typed.
 */
export function shownRows(rows: readonly PaletteSectionView[], { search, made, names, of }: Pick<PaletteView, "search" | "made" | "names" | "of">, text: string): readonly PaletteSectionView[] {
  const found = matching(rows, search ?? text);
  const all = rows.flatMap((section) => section.items);
  const again = names && rowCount(found) === 0 ? readAgain(rows, of ?? text) : null;
  if (!made || all.some((row) => row.value === made.as)) return again?.sections ?? found;
  const make: PaletteSectionView = { title: made.title, items: [made.row] };
  if (rowCount(found) > 0) return [...found, make];
  if (again) return again.whole ? [...again.sections, make] : [make, ...again.sections];
  return [make, { title: made.near.title, items: all.filter((row) => made.near.values.includes(row.value)) }];
}

/**
 * The rows of an open window: in the places they stood in, `held`, each as
 * it is `now`. A pick moves its row to another section on the board; here
 * only its mark changes, so no row jumps from under the cursor. A row the
 * board offers no longer is one not chosen. One chosen meanwhile that was
 * not there — made in the window, or by somebody else — joins at the end,
 * where it moves none. A heading that counts says the number of now.
 */
export function heldRows(held: readonly PaletteSectionView[], now: readonly PaletteSectionView[]): readonly PaletteSectionView[] {
  const current = new Map(now.flatMap((section) => section.items.map((row) => [row.value, { row, title: section.title }] as const)));
  const known = new Set(held.flatMap((section) => section.items.map((row) => row.value)));
  const joined = [...current.values()].filter(({ row }) => row.chosen && !known.has(row.value));
  const kept = held.map((section) => ({
    ...section,
    title: now.find((other) => other.id !== undefined && other.id === section.id)?.title ?? section.title,
    items: section.items.map((row) => current.get(row.value)?.row ?? { ...row, chosen: false }),
  }));
  if (joined.length === 0) return kept;
  const last: PaletteSectionView = kept[kept.length - 1] ?? { title: joined[0].title, items: [] };
  return [...kept.slice(0, -1), { ...last, items: [...last.items, ...joined.map(({ row }) => row)] }];
}

/** The foot's line: why the last press was refused, or what the view says of
 * the text — the newer of the two (`viewNewer`). */
export function footNote(refused: string | null, viewSays: string | null, viewNewer: boolean): string | null {
  return refused === null || viewNewer ? viewSays : refused;
}
