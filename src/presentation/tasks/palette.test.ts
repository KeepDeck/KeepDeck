import { describe, expect, it } from "vitest";
import { footNote, heldRows, matching, rowCount, shownRows, type PaletteRowView, type PaletteSectionView } from "./palette";

const values = (sections: readonly PaletteSectionView[]) => sections.map((section) => section.items.map((row) => row.value));

describe("what a typed text leaves", () => {
  const rows: PaletteRowView[] = [
    { value: "a", key: "task-12", name: "Fix the label row", aside: "2 of 8 done" },
    { value: "b", key: "task-3", name: "Every pane is cut", aside: "unassigned" },
    { value: "c", name: "Tracker audit", also: "tracker-picker-palette" },
  ];
  const left = (text: string) => values(matching([{ title: "All", items: rows }], text)).flat();

  it("asks every word, in any order, of the number, the name and what else it is found by", () => {
    expect(left("row label")).toEqual(["a"]);
    expect(left("ROW  Label ")).toEqual(["a"]);
    expect(left("label pane")).toEqual([]);
    expect(left("task-3")).toEqual(["b"]);
    expect(left("task-3 cut")).toEqual(["b"]);
    expect(left("tracker-picker-palette")).toEqual(["c"]);
    expect(left("   ")).toEqual(["a", "b", "c"]);
  });

  it("finds words, not letters that come in order, and never by what stands at the end", () => {
    // e-p-i-c stand in order in "Every pane is cut".
    expect(left("epic")).toEqual([]);
    expect(left("done")).toEqual([]);
    expect(left("unassigned")).toEqual([]);
  });
});

describe("what a text in the wrong keyboard layout leaves of the app's own names", () => {
  const rows: PaletteSectionView[] = [{ title: "Labels", items: [{ value: "docs", name: "docs" }, { value: "docs-lane", name: "docs-lane" }] }];
  const names = { names: true } as const;
  const shown = (...asked: Parameters<typeof shownRows>) => shownRows(...asked).map(({ title, items }) => [title, ...items.map((row) => (row.sure ? `${row.value}!` : row.value))]);

  it("is read by the other layout, with the one named whole surely it, and says so", () => {
    expect(shown(rows, names, "вщсы")).toEqual([["Labels · Read as “docs”", "docs!", "docs-lane"]]);
    expect(shown(rows, names, "вщс")).toEqual([["Labels · Read as “doc”", "docs", "docs-lane"]]);
  });

  it("is what it was typed as while that finds one, and for a pick of what people write", () => {
    expect(shown([{ title: "Labels", items: [{ value: "вщсы", name: "вщсы" }, ...(rows[0]?.items ?? [])] }], names, "вщсы")).toEqual([["Labels", "вщсы"]]);
    expect(shown(rows, {}, "вщсы")).toEqual([["Labels"]]);
    expect(shown(rows, names, "вщ-нет")).toEqual([["Labels"]]);
  });

  it("makes a label of the text as typed: first, unless a label is named whole by the other layout", () => {
    const made = (text: string) => ({ ...names, search: text, of: text, made: { title: "New", row: { value: text, name: `Create “${text}”`, makes: true as const }, as: text, near: { title: "Close", values: [] } } });
    expect(shown(rows, made("вщсы"), "вщсы")).toEqual([["Labels · Read as “docs”", "docs!", "docs-lane"], ["New", "вщсы"]]);
    expect(shown(rows, made("вщс"), "вщс")).toEqual([["New", "вщс"], ["Labels · Read as “doc”", "docs", "docs-lane"]]);
  });
});

describe("the rows of an open window", () => {
  const row = (value: string, chosen = false): PaletteRowView => ({ value, name: value, chosen });
  const opened: PaletteSectionView[] = [
    { title: "Chosen", items: [row("a", true)] },
    { title: "Rest", items: [row("b"), row("c")] },
  ];

  it("keep their places while the board moves them, and take its marks", () => {
    // b was added and a taken off: the board tells them the other way round.
    const now = [{ title: "Chosen", items: [row("b", true)] }, { title: "Rest", items: [row("a"), row("c")] }];
    const held = heldRows(opened, now);
    expect(values(held)).toEqual([["a"], ["b", "c"]]);
    expect(held.flatMap((section) => section.items.map((one) => one.chosen))).toEqual([false, true, false]);
  });

  it("stand under a heading that counts with the number of now", () => {
    const counted = (title: string, chosen: boolean) => [{ id: "on", title, items: [row("a", chosen)] }, { title: "Rest", items: [row("b", !chosen)] }];
    expect(heldRows(counted("1 of 5", true), counted("2 of 5", false)).map((section) => section.title)).toEqual(["2 of 5", "Rest"]);
  });

  it("stay when the board offers them no longer, not chosen", () => {
    const held = heldRows(opened, [{ title: "Rest", items: [row("c")] }]);
    expect(values(held)).toEqual([["a"], ["b", "c"]]);
    expect(held[0].items[0].chosen).toBe(false);
  });

  it("let one chosen meanwhile join at the end, and leave out one only offered", () => {
    const now = [{ title: "Chosen", items: [row("a", true), row("new", true)] }, { title: "Rest", items: [row("b"), row("c"), row("offered")] }];
    const held = heldRows(opened, now);
    expect(values(held)).toEqual([["a"], ["b", "c", "new"]]);
    expect(rowCount(held)).toBe(4);
    // Held with the rest from then on: taken off again, it does not leave.
    expect(values(heldRows(held, opened))).toEqual([["a"], ["b", "c", "new"]]);
    // A window opened on nothing at all has it alone.
    expect(heldRows([], now)).toEqual([{ title: "Chosen", items: [row("a", true), row("new", true)] }]);
  });
});

describe("a palette's foot", () => {
  it("says the newer of a press refused and what the view says of the text", () => {
    expect(footNote(null, "too long", false)).toBe("too long");
    expect(footNote("refused", null, false)).toBe("refused");
    expect(footNote("refused", "too long", false)).toBe("refused");
    expect(footNote("refused", "too long", true)).toBe("too long");
  });
});
