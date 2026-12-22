/**
 * What a palette shows, over the rows a pick offers it (`picks.ts`): which
 * of them a typed text leaves, and which stand while the window is open.
 * Rules over rows, with no word of what is picked.
 */
import type { StatusRingProps } from "@keepdeck/ui-kit/StatusRing";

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
  /** Stands whatever is typed. */
  stays?: true;
  /** Chosen, as the board says it. */
  chosen?: boolean;
  /** The status ring before it. */
  ring?: StatusRingProps;
}

export interface PaletteSectionView {
  title: string;
  items: readonly PaletteRowView[];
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
}

/** The rows `text` leaves: every typed word is in the row's number, its
 * name or what else it is found by, in any order. */
export function matching(sections: readonly PaletteSectionView[], text: string): readonly PaletteSectionView[] {
  const words = text.toLowerCase().split(/\s+/).filter((word) => word !== "");
  if (words.length === 0) return sections;
  const found = (row: PaletteRowView) => {
    const searched = [row.key ?? "", row.name, row.also ?? ""].join("\n").toLowerCase();
    return row.stays || words.every((word) => searched.includes(word));
  };
  return sections.map((section) => ({ ...section, items: section.items.filter(found) }));
}

/**
 * The rows of an open window: in the places they stood in, `held`, each as
 * it is `now`. A pick moves its row to another section on the board; here
 * only its mark changes, so no row jumps from under the cursor. A row the
 * board offers no longer is one not chosen. One chosen meanwhile that was
 * not there — made in the window, or by somebody else — joins at the end,
 * where it moves none.
 */
export function heldRows(held: readonly PaletteSectionView[], now: readonly PaletteSectionView[]): readonly PaletteSectionView[] {
  const current = new Map(now.flatMap((section) => section.items.map((row) => [row.value, { row, title: section.title }] as const)));
  const known = new Set(held.flatMap((section) => section.items.map((row) => row.value)));
  const joined = [...current.values()].filter(({ row }) => row.chosen && !known.has(row.value));
  const kept = held.map((section) => ({
    ...section,
    items: section.items.map((row) => current.get(row.value)?.row ?? { ...row, chosen: false }),
  }));
  if (joined.length === 0) return kept;
  const last: PaletteSectionView = kept[kept.length - 1] ?? { title: joined[0].title, items: [] };
  return [...kept.slice(0, -1), { ...last, items: [...last.items, ...joined.map(({ row }) => row)] }];
}

/** How many rows `sections` hold. */
export function rowCount(sections: readonly PaletteSectionView[]): number {
  return sections.reduce((count, section) => count + section.items.length, 0);
}
