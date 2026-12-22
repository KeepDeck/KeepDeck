import { describe, expect, it } from "vitest";
import { clampCursor, firstCursor, paletteItemClassName, paletteKeys, paletteRowHeight, paletteRows, pressOf, type PaletteItem } from "./paletteRows";

const SECTIONS = [
  { title: "Tasks", items: [{ value: "a", name: "Draft the skill" }, { value: "b", name: "Ship" }] },
  { title: "Emptied", items: [] },
  { title: "More", items: [{ value: "c", name: "Review the skill" }] },
];

describe("paletteRows", () => {
  it("lays every section out as one list, rows numbered across them all, a section with no row left out", () => {
    const { rows, count } = paletteRows(SECTIONS);
    expect(rows.map((row) => (row.kind === "section" ? row.title : `${row.at}:${row.item.value}`))).toEqual(["Tasks", "0:a", "1:b", "More", "2:c"]);
    expect(count).toBe(3);
    expect(paletteRows([])).toEqual({ rows: [], count: 0 });
  });
});

describe("the palette's cursor", () => {
  it("stays on a row that is there", () => {
    expect(clampCursor(5, 2)).toBe(1);
    expect(clampCursor(0, 0)).toBe(0);
  });

  it("starts on the first not chosen of several, on the chosen one of one, and on what a text found", () => {
    const row = (value: string, chosen: boolean) => ({ value, name: value, chosen });
    const several = [{ title: "Chosen", items: [row("a", true), row("b", true)] }, { title: "Rest", items: [row("c", false), row("d", false)] }];
    expect(firstCursor(several, true, "")).toBe(2);
    expect(firstCursor(several.slice(0, 1), true, "")).toBe(0);
    expect(firstCursor(several, true, "a")).toBe(0);
    expect(firstCursor(several, true, " ")).toBe(2);
    const last = [{ title: "Team", items: [row("a", false), row("b", false)] }, { title: "Nobody", items: [row("", true)] }];
    expect(firstCursor(last, false, "")).toBe(2);
    expect(firstCursor(last.slice(0, 1), false, "")).toBe(0);
    expect(firstCursor([], true, "")).toBe(0);
  });
});

describe("a palette row's look", () => {
  const height = (item: Omit<PaletteItem, "value">) => paletteRowHeight({ kind: "item", key: "x", item: { value: "x", ...item }, at: 0 });

  it("guesses a heading shorter than a row, and a name by the lines its columns leave it", () => {
    expect(paletteRowHeight({ kind: "section", key: "s", title: "Tasks" })).toBe(28);
    expect(height({ name: "Ship" })).toBe(32);
    // One line alone, two beside a number and a slug.
    const name = "Limits contract v2: windows, startsAt, extra usage and what a wallet holds";
    expect(height({ name })).toBe(32);
    expect(height({ name, key: "task-1234", aside: "limits-contract-v2" })).toBe(50);
  });

  it("marks the highlighted one, and one whose pick is on its way", () => {
    expect(paletteItemClassName(true, false)).toBe("palette__item palette__item--active");
    expect(paletteItemClassName(false, true)).toBe("palette__item palette__item--busy");
  });
});

describe("a press on a row", () => {
  it("adds or takes off and leaves the window, with several to choose", () => {
    expect(pressOf({ value: "a", name: "a" }, true)).toEqual({ closes: false, picks: true });
    expect(pressOf({ value: "a", name: "a", chosen: true }, true)).toEqual({ closes: false, picks: true });
  });

  it("closes with one to choose, and asks nothing for the one chosen", () => {
    expect(pressOf({ value: "a", name: "a" }, false)).toEqual({ closes: true, picks: true });
    expect(pressOf({ value: "a", name: "a", chosen: true }, false)).toEqual({ closes: true, picks: false });
  });

  it("does nothing while the row's pick is on its way", () => {
    expect(pressOf({ value: "a", name: "a", busy: true }, true)).toEqual({ closes: false, picks: false });
  });
});

describe("the palette's keys", () => {
  const said = (several: boolean, count: number) => paletteKeys(several, count).map(({ keys, does }) => `${keys.join("")} ${does}`);

  it("say what each does for one to choose and for several, and only how to leave with no row", () => {
    expect(said(false, 3)).toEqual(["↑↓ choose", "↵ pick", "esc close"]);
    expect(said(true, 3)).toEqual(["↑↓ choose", "↵ add or remove", "esc done"]);
    expect(said(true, 0)).toEqual(["esc close"]);
  });
});
