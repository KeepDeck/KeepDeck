import { describe, expect, it } from "vitest";
import { sourceFile } from "@keepdeck/code-kit";
import { findText, moveCaret, rowFor, selectedText, selectWord } from "./sourceSelection";

describe("file coordinates", () => {
  const source = sourceFile("A\t😀é\r\n\r\nline\n");
  it("preserves original line endings and ignores display placeholders when dragging backwards", () => {
    expect(selectedText({ source, side: "before", anchor: source.starts[2], focus: 1 })).toBe("\t😀é\r\n\r\n");
    expect(rowFor(source, source.text.length)).toBe(3);
    expect(rowFor(source, 7)).toBe(0);
    expect(rowFor(source, 8)).toBe(1);
    expect(selectWord(source, 11)).toEqual({ anchor: 10, focus: 14 });
  });

  it("steps over graphemes and CRLF in either direction", () => {
    const stops = [0, 1, 2, 4, 6, 8, 10, 11, 12, 13, 14, 15];
    for (let i = 1; i < stops.length; i++) {
      expect(moveCaret(source, stops[i - 1], "ArrowRight", 3, false)).toBe(stops[i]);
      expect(moveCaret(source, stops[i], "ArrowLeft", 3, false)).toBe(stops[i - 1]);
    }
    expect(moveCaret(source, 13, "PageUp", 2, false)).toBe(2);
    expect(moveCaret(source, 1, "ArrowDown", 2, true)).toBe(source.text.length);
  });

  it("searches the source with wraparound and without matching across a missing line break", () => {
    const file = sourceFile("one\nnone");
    expect(findText(file, "one", 3, false)?.anchor).toBe(5);
    expect(findText(file, "one", 8, false)?.anchor).toBe(0);
    expect(findText(file, "one", 0, true)?.anchor).toBe(5);
    expect(findText(file, "oneon", 0, true)).toBeNull();
  });
});
