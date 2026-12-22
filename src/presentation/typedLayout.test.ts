import { describe, expect, it } from "vitest";
import { otherLayout } from "./typedLayout";

describe("a text by the other keyboard layout", () => {
  it("is what the same keys give there, either way, whatever the case", () => {
    expect(["ыефегы", "вщту", "шьзд-1", "Вщту"].map(otherLayout)).toEqual(["status", "done", "impl-1", "done"]);
    expect(["ntcn", "ghbdtn vbh"].map(otherLayout)).toEqual(["тест", "привет мир"]);
  });

  it("knows the letters that stand on a punctuation key", () => {
    expect(["хъжэбюё", ",f;f"].map(otherLayout)).toEqual(["[];',.`", "бажа"]);
  });

  it("is none for one letter, for nothing, and for what reads the same", () => {
    expect(["ы", " ы ", "", "  ", "12-3"].map(otherLayout)).toEqual([null, null, null, null, null]);
  });
});
