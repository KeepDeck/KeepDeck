// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useHighlights } from "./useHighlight";
import { MAX_HIGHLIGHT_LINE_CHARS } from "./limits";
import type { LineTokens } from "./tokens";

/** One run per line, colored by the text — enough to tell documents apart. */
const tokenizeLines = vi.fn(
  async (text: string, lang: string): Promise<LineTokens[] | null> =>
    lang === "none" ? null : text.split("\n").map((line) => [{ text: line, color: `#${line}` }]),
);
vi.mock("./highlighter", () => ({
  scheduleHighlight: (text: string, lang: string) => ({
    result: tokenizeLines(text, lang),
    cancelQueued: () => false,
  }),
}));

describe("useHighlights", () => {
  let root: Root;
  let seen: (LineTokens[][] | null)[];

  function Probe({ texts, lang }: { texts: readonly string[] | null; lang: string | null }) {
    seen.push(useHighlights(texts, lang));
    return null;
  }

  const render = async (texts: readonly string[] | null, lang: string | null = "ts") => {
    await act(async () => root.render(createElement(Probe, { texts, lang })));
    await act(async () => {});
  };
  const last = () => seen[seen.length - 1];

  beforeEach(() => {
    seen = [];
    tokenizeLines.mockClear();
    root = createRoot(document.createElement("div"));
  });
  afterEach(() => {
    act(() => root.unmount());
  });

  it("is plain first, then every document's lines, in order", async () => {
    await render(["a\nb", "c"]);
    expect(seen[0]).toBeNull();
    expect(last()).toEqual([
      [[{ text: "a", color: "#a" }], [{ text: "b", color: "#b" }]],
      [[{ text: "c", color: "#c" }]],
    ]);
  });

  it("shares identical sides and computes only the changed side, until the language changes", async () => {
    await render(["a", "a"]);
    expect(tokenizeLines).toHaveBeenCalledTimes(1);
    expect(last()?.[0]).toBe(last()?.[1]);
    await render(["a", "b"]);
    await render(["a", "b"]);
    expect(tokenizeLines).toHaveBeenCalledTimes(2);
    await render(["a", "c"]);
    expect(tokenizeLines).toHaveBeenCalledTimes(3);
    expect(last()?.[1]).toEqual([[{ text: "c", color: "#c" }]]);
    await render(["a", "b"]);
    expect(tokenizeLines).toHaveBeenCalledTimes(3);
    await render(["a", "b"], "tsx");
    expect(tokenizeLines).toHaveBeenCalledTimes(5);
  });

  it("keeps a pending side across replacements and retries a missing result", async () => {
    let finish: (lines: LineTokens[]) => void = () => {};
    tokenizeLines.mockImplementationOnce(
      () => new Promise((resolve) => (finish = resolve)),
    );
    await render(["a", "b"]);
    tokenizeLines.mockResolvedValueOnce(null);
    await render(["a", "c"]);
    await act(async () => finish([[{ text: "a" }]]));
    expect(last()).toBeNull();
    expect(tokenizeLines).toHaveBeenCalledTimes(3);
    await render(["a"]);
    await render(["a", "c"]);
    expect(last()).toEqual([[[{ text: "a" }]], [[{ text: "c", color: "#c" }]]]);
    expect(tokenizeLines).toHaveBeenCalledTimes(4);
  });

  it("keeps an oversized side while visible and recomputes it after eviction", async () => {
    const large = "x".repeat(3000).concat("\n").repeat(100);
    await render([large, "a"]);
    const original = last()?.[0];
    const small = last()?.[1];
    expect(original).toHaveLength(101);
    await render([large, "b"]);
    expect(last()?.[0]).toBe(original);
    await render(["b"]);
    await render([large, "a"]);
    expect(last()?.[0]).not.toBe(original);
    expect(last()?.[0]).toEqual(original);
    expect(last()?.[1]).toBe(small);
  });

  it("never shows the previous texts' colors for new ones", async () => {
    await render(["a"]);
    let resolve: (lines: LineTokens[]) => void = () => {};
    tokenizeLines.mockImplementationOnce(
      () => new Promise((done) => (resolve = done)),
    );
    await render(["b"]);
    expect(last()).toBeNull();
    await act(async () => resolve([[{ text: "b" }]]));
    expect(last()).toEqual([[[{ text: "b" }]]]);
  });

  it("is all or nothing: one document over the limits leaves every one plain", async () => {
    await render(["a", "x".repeat(MAX_HIGHLIGHT_LINE_CHARS + 1)]);
    expect(tokenizeLines).not.toHaveBeenCalled();
    expect(last()).toBeNull();
  });

  it("stays plain for no documents, no language, or one the kit didn't load", async () => {
    await render([]);
    await render(["a"], null);
    await render(["a"], "none");
    expect(seen.every((value) => value === null)).toBe(true);
  });
});
