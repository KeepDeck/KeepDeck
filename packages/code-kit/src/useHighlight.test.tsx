// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useHighlights } from "./useHighlight";
import { MAX_HIGHLIGHT_LINE_CHARS } from "./limits";
import type { HighlightedDocument } from "./packed";

/** One run per source line makes mixed-up versions visible. */
function documentOf(text: string): HighlightedDocument {
  const lines = text.split("\n");
  return { lineCount: lines.length, line: (i) => [{ text: lines[i] }] };
}

const requestDocument = vi.fn(async (text: string, lang: string) =>
  lang === "none" ? null : documentOf(text),
);
vi.mock("./highlighter", () => ({
  scheduleHighlight: (text: string, lang: string) => ({
    result: requestDocument(text, lang),
    cancelQueued: () => false,
  }),
}));

describe("useHighlights", () => {
  let root: Root;
  let seen: (HighlightedDocument[] | null)[];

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
    requestDocument.mockClear();
    root = createRoot(document.createElement("div"));
  });
  afterEach(() => {
    act(() => root.unmount());
  });

  it("is plain first, then every document's lines, in order", async () => {
    await render(["a\nb", "c"]);
    expect(seen[0]).toBeNull();
    expect(last()?.[0].line(1)).toEqual([{ text: "b" }]);
    expect(last()?.[1].line(0)).toEqual([{ text: "c" }]);
  });

  it("shares identical sides and computes only the changed side, until the language changes", async () => {
    await render(["a", "a"]);
    expect(requestDocument).toHaveBeenCalledTimes(1);
    expect(last()?.[0]).toBe(last()?.[1]);
    await render(["a", "b"]);
    await render(["a", "b"]);
    expect(requestDocument).toHaveBeenCalledTimes(2);
    await render(["a", "c"]);
    expect(requestDocument).toHaveBeenCalledTimes(3);
    expect(last()?.[1].line(0)).toEqual([{ text: "c" }]);
    await render(["a", "b"]);
    expect(requestDocument).toHaveBeenCalledTimes(3);
    await render(["a", "b"], "tsx");
    expect(requestDocument).toHaveBeenCalledTimes(5);
  });

  it("keeps a pending side across replacements and retries a missing result", async () => {
    let finish: (lines: HighlightedDocument) => void = () => {};
    requestDocument.mockImplementationOnce(
      () => new Promise((resolve) => (finish = resolve)),
    );
    await render(["a", "b"]);
    requestDocument.mockResolvedValueOnce(null);
    await render(["a", "c"]);
    await act(async () => finish(documentOf("a")));
    expect(last()).toBeNull();
    expect(requestDocument).toHaveBeenCalledTimes(3);
    await render(["a"]);
    await render(["a", "c"]);
    expect(last()?.[1].line(0)).toEqual([{ text: "c" }]);
    expect(requestDocument).toHaveBeenCalledTimes(4);
  });

  it("keeps an oversized side while visible and recomputes it after eviction", async () => {
    const large = "x".repeat(3000).concat("\n").repeat(100);
    await render([large, "a"]);
    const original = last()?.[0];
    const small = last()?.[1];
    expect(original?.lineCount).toBe(101);
    await render([large, "b"]);
    expect(last()?.[0]).toBe(original);
    await render(["b"]);
    await render([large, "a"]);
    expect(last()?.[0]).not.toBe(original);
    expect(last()?.[0].line(1)).toEqual(original?.line(1));
    expect(last()?.[1]).toBe(small);
  });

  it("never shows the previous texts' colors for new ones", async () => {
    await render(["a"]);
    let resolve: (lines: HighlightedDocument) => void = () => {};
    requestDocument.mockImplementationOnce(
      () => new Promise((done) => (resolve = done)),
    );
    await render(["b"]);
    expect(last()).toBeNull();
    await act(async () => resolve(documentOf("b")));
    expect(last()?.[0].line(0)).toEqual([{ text: "b" }]);
  });

  it("is all or nothing: one document over the limits leaves every one plain", async () => {
    await render(["a", "x".repeat(MAX_HIGHLIGHT_LINE_CHARS + 1)]);
    expect(requestDocument).not.toHaveBeenCalled();
    expect(last()).toBeNull();
  });

  it("stays plain for no documents, no language, or one the kit didn't load", async () => {
    await render([]);
    await render(["a"], null);
    await render(["a"], "none");
    expect(seen.every((value) => value === null)).toBe(true);
  });
});
