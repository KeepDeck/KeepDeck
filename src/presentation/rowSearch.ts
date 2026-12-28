/**
 * Which rows of a palette a typed text leaves: by the words in them, and by
 * the other keyboard layout. For any row that has a name; the caller's own
 * fields stay on it.
 */
import { otherLayout } from "./typedLayout";

/** What of a row is searched. */
export interface SearchedRow {
  name: string;
  /** Its number. */
  key?: string;
  /** What else it is found by, though the row does not show it as its own. */
  also?: string;
  /** It is surely what was typed: the highlight starts on it. */
  sure?: boolean;
}

export interface RowSection<Row extends SearchedRow> {
  title: string;
  items: readonly Row[];
}

const wordsIn = (text: string) => text.toLowerCase().split(/\s+/).filter(Boolean);

function rowMatcher(words: string[], alternate?: string[]) {
  return (row: SearchedRow) => {
    const searched = [row.key ?? "", row.name, row.also ?? ""].join("\n").toLowerCase();
    const has = (word: string) => searched.includes(word);
    return words.every(has) || (alternate !== undefined && alternate.every(has));
  };
}

/** When only existence matters, either reading of the whole query suffices. */
export function matchesEitherLayout(text: string) {
  const other = otherLayout(text.trim());
  return rowMatcher(wordsIn(text), other === null ? undefined : wordsIn(other));
}

/** The rows `text` leaves: every typed word is in the row's number, its
 * name or what else it is found by, in any order. */
export function matching<Row extends SearchedRow>(sections: readonly RowSection<Row>[], text: string): readonly RowSection<Row>[] {
  const words = wordsIn(text);
  if (words.length === 0) return sections;
  const found = rowMatcher(words);
  return sections.map((section) => ({ ...section, items: section.items.filter(found) }));
}

/** A heading over rows found by `text`, read by the other layout. */
export function readAs(title: string, text: string): string {
  return `${title} · Read as “${text}”`;
}

/** The rows `text` leaves by the other keyboard layout, under headings that
 * say so, and whether it names one whole: that one it surely is. Null when it
 * leaves none. */
export function readAgain<Row extends SearchedRow>(rows: readonly RowSection<Row>[], text: string): { sections: readonly RowSection<Row>[]; whole: boolean } | null {
  const other = otherLayout(text.trim());
  const found = other === null ? [] : matching(rows, other);
  if (other === null || rowCount(found) === 0) return null;
  const isWhole = (row: Row) => [row.name, row.also].some((name) => name?.toLowerCase() === other);
  return {
    sections: found.map(({ title, items }) => ({ title: readAs(title, other), items: items.map((row) => (isWhole(row) ? { ...row, sure: true } : row)) })),
    whole: found.some((section) => section.items.some(isWhole)),
  };
}

/** How many rows `sections` hold. */
export function rowCount(sections: readonly RowSection<SearchedRow>[]): number {
  return sections.reduce((count, section) => count + section.items.length, 0);
}
