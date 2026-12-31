import { describe, expect, it } from "vitest";
import { dropdownView, pickerKeyOf } from "./dropdownView";

const base = { options: [{ value: "a", label: "A" }, { value: "b", label: "B", disabled: true }], value: "a", open: true, variant: "field" as const, size: "md" as const, quiet: false };

describe("dropdownView — the Dropdown's decisions", () => {
  it("draws the menu only while open with something to pick", () => {
    expect(dropdownView(base).menuOpen).toBe(true);
    expect(dropdownView({ ...base, open: false }).menuOpen).toBe(false);
    expect(dropdownView({ ...base, options: [] }).menuOpen).toBe(false);
    expect(dropdownView({ ...base, options: [base.options[0]] }).menuOpen).toBe(true);
  });

  it("names the picked option in the closed control, or the raw value", () => {
    expect(dropdownView(base).current).toBe("A");
    expect(dropdownView({ ...base, value: "z" }).current).toBe("z");
  });

  it("shows a picked option's own closed-control words when its menu row carries more", () => {
    const rich = [{ value: "a", label: "A · $12 · 40%", current: "A" }, { value: "b", label: "B" }];
    expect(dropdownView({ ...base, options: rich }).current).toBe("A");
    expect(dropdownView({ ...base, options: rich, value: "b" }).current).toBe("B");
    // The menu still lists the full row.
    expect(dropdownView({ ...base, options: rich }).items[0]?.label).toBe("A · $12 · 40%");
  });

  it("opens nothing while the whole control idles", () => {
    expect(dropdownView({ ...base, disabled: true }).menuOpen).toBe(false);
    expect(dropdownView({ ...base, disabled: true }).current).toBe("A");
  });

  it("stands a search's keys on the picked option while nothing is typed, and else on the first that can be picked", () => {
    const options = [{ value: "gone", label: "Gone", disabled: true }, { value: "a", label: "A" }, { value: "b", label: "B" }];
    const stands = (text: string) => {
      const view = dropdownView({ ...base, options, value: "b", search: { left: options, text, stood: null } });
      return view.items[view.standsAt]?.value;
    };
    expect([stands(""), stands("  ")]).toEqual(["b", "b"]);
    expect(stands("o")).toBe("a");
  });

  it("marks the picked option alone, and carries a refused one as refused", () => {
    expect(dropdownView(base).items).toEqual([
      { value: "a", label: "A", disabled: false, selected: true, className: "dropdown__option dropdown__option--active" },
      { value: "b", label: "B", disabled: true, selected: false, className: "dropdown__option" },
    ]);
  });

  it("dresses the control by its variant, size and quiet, and sizes the menu from the anchor or its content", () => {
    expect(dropdownView(base).className).toBe("dropdown");
    expect(dropdownView({ ...base, variant: "inline", size: "sm", quiet: true, className: "x" }).className).toBe(
      "dropdown dropdown--inline dropdown--sm dropdown--quiet x",
    );
    expect([dropdownView(base).widthFrom, dropdownView({ ...base, variant: "inline" }).widthFrom]).toEqual(["anchor", "content"]);
    // A small field is as wide as its picked value (a toolbar's team picker): its menu takes
    // the options' width, or a longer option is cut to the value's few letters.
    expect(dropdownView({ ...base, size: "sm" }).widthFrom).toBe("content");
  });

  it("takes every plain key while open, and none but a held Enter's repeat while closed", () => {
    const does = (key: string, menuOpen: boolean, more: object = {}) =>
      pickerKeyOf({ key, repeat: false, metaKey: false, ctrlKey: false, altKey: false, ...more }, menuOpen);
    const keys = ["Escape", "Tab", "Enter", " ", "ArrowDown", "k", "F5"];
    expect(keys.map((key) => does(key, true))).toEqual(["close", "close", "press", "press", "seek", "seek", "seek"]);
    expect(keys.map((key) => does(key, false))).toEqual(keys.map(() => "pass"));
    expect([does("Enter", true, { repeat: true }), does("Enter", false, { repeat: true })]).toEqual(["drop", "drop"]);
    expect([{ metaKey: true }, { ctrlKey: true }, { altKey: true }].map((chord) => does("k", true, chord))).toEqual(["pass", "pass", "pass"]);
  });
});
