import { describe, expect, it } from "vitest";
import { cursorStep, cursorStop, inChord } from "./cursorStep";

describe("the keyboard among things in a row", () => {
  it("goes to what a key names, at the ends no further, and nowhere by another key", () => {
    const to = { ArrowLeft: -1, ArrowRight: 5, Home: 2 };
    expect(["ArrowLeft", "ArrowRight", "Home", "x"].map((key) => cursorStep(key, { first: 0, last: 4 }, to))).toEqual([0, 4, 2, null]);
  });

  it("stops at the one it was on last, or at the last of them", () => {
    expect([cursorStop(["a", "b", "c"], "a"), cursorStop(["a", "b", "c"], null), cursorStop(["b", "c"], "a")]).toEqual([0, 2, 1]);
  });

  it("is not walked by a chord", () => {
    const plain = { metaKey: false, ctrlKey: false, altKey: false };
    expect([plain, { ...plain, metaKey: true }, { ...plain, ctrlKey: true }, { ...plain, altKey: true }].map(inChord)).toEqual([false, true, true, true]);
  });
});
