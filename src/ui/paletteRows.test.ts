import { describe, expect, it, vi } from "vitest";
import { paletteBindings } from "../presentation/palette/shortcuts";
import { firstCursor, heldAt, paletteItemClassName, paletteRowHeight, paletteRows, pressOf, takesPress, type PaletteItem } from "./paletteRows";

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
  it("is on its row wherever that stands now, and on none once it is gone", () => {
    const { rows } = paletteRows(SECTIONS);
    expect([heldAt(rows, "c"), heldAt(rows, "gone"), heldAt(rows, null)]).toEqual([2, null, null]);
    expect(heldAt(paletteRows([{ title: "First", items: [{ value: "z", name: "Z" }] }, ...SECTIONS]).rows, "c")).toBe(3);
  });

  it("takes no press while the rows are an older text's, and with some still to come only a sure one or one pointed at", () => {
    const plain = { value: "a", name: "A" };
    const sure = { ...plain, sure: true };
    expect([takesPress(plain, null, false), takesPress(sure, "all", true)]).toEqual([true, false]);
    expect([takesPress(plain, "first", false), takesPress(plain, "first", true), takesPress(sure, "first", false)]).toEqual([false, true, true]);
  });

  it("starts on the first not chosen of several, on the chosen one of one, and on what a text found", () => {
    const row = (value: string, chosen: boolean) => ({ value, name: value, chosen });
    const several = [{ title: "Chosen", items: [row("a", true), row("b", true)] }, { title: "Rest", items: [row("c", false), row("d", false)] }];
    expect(firstCursor(several, true, "")).toBe(2);
    expect(firstCursor(several.slice(0, 1), true, "")).toBe(0);
    expect(firstCursor(several, true, " ")).toBe(2);
    const last = [{ title: "Team", items: [row("a", false), row("b", false)] }, { title: "Nobody", items: [row("", true)] }];
    expect(firstCursor(last, false, "")).toBe(2);
    expect(firstCursor(last.slice(0, 1), false, "")).toBe(0);
    expect(firstCursor([], true, "")).toBe(0);
  });

  it("starts, under a text, on the row that goes by that very name, wherever it stands and whether chosen or not", () => {
    const label = (name: string, chosen = false) => ({ value: name, name, chosen });
    for (const chosen of [true, false]) {
      expect(firstCursor([{ title: "", items: [label("build", chosen), label("ui")] }], true, "ui")).toBe(1);
      expect(firstCursor([{ title: "", items: [label("build", chosen), label("ui", true)] }], true, " UI ")).toBe(1);
    }
    const task = (key: string) => ({ value: key, key, name: "Work" });
    expect(firstCursor([{ title: "", items: [task("task-12"), task("task-1")] }], false, "task-1")).toBe(1);
    const page = (also: string) => ({ value: also, name: "A page", also });
    expect(firstCursor([{ title: "", items: [page("audit-2"), page("audit")] }], true, "audit")).toBe(1);
    // Its own name, before another that only goes by it.
    expect(firstCursor([{ title: "", items: [{ ...label("api"), also: "web" }, label("web")] }], false, "web")).toBe(1);
  });

  it("else, of several, on the first not chosen — a row to make one too — and of one on the first found", () => {
    const row = (name: string, chosen?: boolean) => ({ value: name, name, chosen });
    const found = [{ title: "On the task", items: [row("build", true), row("ui-kit", true)] }, { title: "New", items: [row("Create label “ui”")] }];
    expect(firstCursor(found, true, "ui")).toBe(2);
    expect(firstCursor(found.slice(0, 1), true, "ui")).toBe(0);
    expect(firstCursor([{ title: "", items: [row("b"), row("c", true)] }], false, "x")).toBe(0);
    // What the text surely means, before a task of that very name.
    expect(firstCursor([{ title: "", items: [row("done"), { ...row("Status: Done"), sure: true }] }], false, "done")).toBe(1);
  });
});

describe("a palette row's look", () => {
  const height = (item: Omit<PaletteItem, "value">) => paletteRowHeight({ kind: "item", key: "x", item: { value: "x", ...item }, at: 0 });

  it("guesses a heading shorter than a row, and a name by the lines its columns leave it", () => {
    expect(paletteRowHeight({ kind: "section", key: "s", title: "Tasks" })).toBe(26);
    expect(height({ name: "Ship" })).toBe(32);
    // One line alone, two beside a number and a slug.
    const name = "Limits contract v2: windows, startsAt, extra usage and what a wallet holds";
    expect(height({ name })).toBe(32);
    // Its reason under it.
    expect(height({ name: "Done", refusal: "This epic still has open work" })).toBe(50);
    expect(height({ name, key: "task-1234", aside: "limits-contract-v2" })).toBe(50);
  });

  it("marks the highlighted one, and one whose pick is on its way", () => {
    expect(paletteItemClassName(true, {})).toBe("palette__item palette__item--active");
    expect(paletteItemClassName(false, { busy: true })).toBe("palette__item palette__item--busy");
    expect(paletteItemClassName(true, { refusal: "why" })).toBe("palette__item palette__item--active palette__item--refused");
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

  it("leaves the window on a row that keeps it, with one to choose too", () => {
    expect(pressOf({ value: "a", name: "a", stays: true }, false)).toEqual({ closes: false, picks: true });
    expect(pressOf({ value: "a", name: "a", stays: true, busy: true }, false)).toEqual({ closes: false, picks: false });
  });

  it("does nothing on a row refused, or while its pick is on its way", () => {
    expect(pressOf({ value: "a", name: "a", refusal: "why" }, false)).toEqual({ closes: false, picks: false });
    expect(pressOf({ value: "a", name: "a", busy: true }, true)).toEqual({ closes: false, picks: false });
  });
});

describe("the palette's keys", () => {
  const said = (several: boolean, count: number, back = false, moreDoes: string | null = null) => paletteBindings({
    next: vi.fn(), previous: vi.fn(), pick: vi.fn(), close: vi.fn(),
    back: back ? vi.fn() : undefined, more: moreDoes ? { label: moreDoes, run: vi.fn() } : undefined,
  }, count, several, true).hints.map(({ keys, does }) => `${keys.join("")} ${does}`);

  it("say what each does for one to choose and for several, and only how to leave with no row", () => {
    expect(said(false, 3)).toEqual(["↑ ", "↓ choose", "↵ pick", "esc close"]);
    expect(said(true, 3)).toEqual(["↑ ", "↓ choose", "↵ add or remove", "esc done"]);
    expect(said(true, 0)).toEqual(["esc close"]);
    expect(said(false, 3, true)).toEqual(["↑ ", "↓ choose", "↵ pick", "⌘↵tab⌫ back", "esc close"]);
    expect(said(false, 0, true)).toEqual(["⌘↵tab⌫ back", "esc close"]);
    expect(said(false, 3, false, "actions")).toEqual(["↑ ", "↓ choose", "↵ pick", "tab actions", "esc close"]);
  });
});

it("never dispatches ambiguous section shortcuts or lets them replace navigation", () => {
  const cycle = vi.fn();
  const keys = { next: vi.fn(), previous: vi.fn(), close: vi.fn(), pick: vi.fn(), cycle };
  const local = ["Control+KeyS", "Control+KeyS", "Tab"].map((chord, i) => ({ chord, run: vi.fn(), label: "local", id: String(i) }));
  const { bindings, hints, conflicts } = paletteBindings({ ...keys, local }, 0, false, true);
  expect(conflicts).toEqual(local);
  expect(bindings.has("Control+KeyS")).toBe(false);
  expect(hints.some(({ does }) => does === "local")).toBe(false);
  bindings.get("Tab")?.run();
  expect(cycle).toHaveBeenCalledWith(1);
});
