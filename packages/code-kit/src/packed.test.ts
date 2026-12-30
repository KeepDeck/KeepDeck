import { describe, expect, it } from "vitest";
import { indexSource } from "./source";
import { highlightedDocument, isPackedLines, packThemed, RangeBuilder, readLine } from "./packed";

describe("packed highlights", () => {
  it("transfers one multiline style without splitting CRLF or surrogate pairs", () => {
    const text = "a😀\r\n\r\nβ c\n";
    const style = { color: "#c00", italic: true };
    const builder = new RangeBuilder(text);
    builder.add(1, 8, style);
    const packed = builder.finish();
    const copy: unknown = structuredClone(packed, { transfer: [packed.rows.buffer, packed.runs.buffer] });
    expect(packed.runs.byteLength).toBe(0);
    if (!isPackedLines(copy)) throw new Error("invalid transfer");
    const doc = highlightedDocument(text, indexSource(text), copy);
    expect(doc?.lineCount).toBe(4);
    expect(doc?.line(2)).toEqual([{ text: "β", ...style }, { text: " c" }]);
    expect(doc?.line(0)).toEqual([{ text: "a" }, { text: "😀", ...style }]);
    expect(doc?.line(1)).toEqual([]);
    expect(doc?.line(3)).toEqual([]);
  });

  it("validates a row only when read, falling back to its exact source", () => {
    const text = "ab\n😀b";
    const builder = new RangeBuilder(text);
    builder.add(0, text.length, { color: "#f00" });
    const packed = builder.finish();
    const starts = indexSource(text);
    for (const bad of [[3, 4, 0], [3, 7, 0], [3, 6, 9], [1, 6, 0]]) {
      packed.runs.set(bad, 3);
      expect(readLine(text, packed, 1, starts)).toEqual([{ text: "😀b" }]);
      expect(readLine(text, packed, 0, starts)).toEqual([{ text: "ab", color: "#f00" }]);
    }
    packed.rows[1] = 100;
    expect(readLine(text, packed, 0, starts)).toEqual([{ text: "ab" }]);
  });

  it("keeps aligned Shiki styles and discards drift without shifting later lines", () => {
    const text = "let a\r\n// ok\nmissing";
    const packed = packThemed(text, [
      [{ content: "let", color: "#aaa" }, { content: " b" }],
      [{ content: "// ok", fontStyle: 1, color: "#fff" }],
    ]);
    const starts = indexSource(text);
    expect(readLine(text, packed, 0, starts)).toEqual([{ text: "let a" }]);
    expect(readLine(text, packed, 1, starts)).toEqual([{ text: "// ok", color: "#fff", italic: true }]);
    expect(readLine(text, packed, 2, starts)).toEqual([{ text: "missing" }]);
  });
});
