import { describe, expect, it } from "vitest";
import { takesKeyboard } from "./terminalView";

describe("takesKeyboard", () => {
  it("takes the keyboard when the view starts to take input, and at no other change", () => {
    expect(takesKeyboard(false, true)).toBe(true);
    expect(takesKeyboard(true, true)).toBe(false);
    expect(takesKeyboard(true, false)).toBe(false);
    expect(takesKeyboard(false, false)).toBe(false);
  });
});
