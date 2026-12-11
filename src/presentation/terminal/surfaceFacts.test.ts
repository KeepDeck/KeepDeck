import { describe, expect, it } from "vitest";
import type { TerminalFact } from "../../ipc/generated/terminal/TerminalFact";
import { heard, NO_FACTS, resizesHoles, rootSurface } from "./surfaceFacts";

const hear = (...facts: TerminalFact[]) => facts.reduce(heard, NO_FACTS);

describe("heard — what the page knows of the window's terminals", () => {
  it("keeps the display's cell, scale and scroller style as last told", () => {
    const facts = hear(
      { kind: "scale", scale: 2 },
      { kind: "cellMetrics", cell: { width: 16, height: 32 } },
      { kind: "scrollerStyle", style: "overlay", track: 0 },
      { kind: "scale", scale: 1 },
      { kind: "cellMetrics", cell: { width: 8, height: 16 } },
      { kind: "scrollerStyle", style: "legacy", track: 15 },
    );
    expect(facts).toMatchObject({ cell: { metrics: { width: 8, height: 16 }, scale: 1 }, scale: 1, scroller: "legacy", track: 15 });
    expect(NO_FACTS.track).toBe(0);
  });

  it("keeps a cell with the scale it came under, until the cell of a new scale comes", () => {
    const measured = hear({ kind: "scale", scale: 2 }, { kind: "cellMetrics", cell: { width: 16, height: 32 } });
    const rescaled = heard(measured, { kind: "scale", scale: 1 });
    expect(rescaled).toMatchObject({ cell: { metrics: { width: 16, height: 32 }, scale: 2 }, scale: 1 });
    // A cell is measured at a scale: one told before any is no cell.
    expect(hear({ kind: "cellMetrics", cell: { width: 16, height: 32 } }).cell).toBeNull();
  });

  it("keeps each terminal's last title, by its session", () => {
    const facts = hear(
      { kind: "title", session: 1, title: "one" },
      { kind: "title", session: 2, title: "two" },
      { kind: "title", session: 1, title: "one again" },
    );
    expect([...facts.titles]).toEqual([
      [1, "one again"],
      [2, "two"],
    ]);
  });

  it("forgets a terminal's title at its last word, and only its own", () => {
    const facts = hear(
      { kind: "title", session: 1, title: "one" },
      { kind: "title", session: 2, title: "two" },
      { kind: "freed", session: 1 },
    );
    expect([...facts.titles]).toEqual([[2, "two"]]);
    // A terminal freed with no title changes nothing.
    expect(heard(facts, { kind: "freed", session: 3 })).toBe(facts);
  });

  it("changes nothing it keeps when a terminal falls, launches, is entered, moves its caret, selects, is hovered or finds", () => {
    const facts = hear({ kind: "title", session: 1, title: "one" });
    expect(heard(facts, { kind: "fell", session: 1 })).toBe(facts);
    expect(heard(facts, { kind: "launched", session: 1 })).toBe(facts);
    expect(heard(facts, { kind: "entered", session: 1, entry: { kind: "text" } })).toBe(facts);
    expect(heard(facts, { kind: "caret", view: 1, col: 2, row: 0 })).toBe(facts);
    expect(heard(facts, { kind: "selected", view: 1, has: true })).toBe(facts);
    expect(heard(facts, { kind: "hover", view: 1, cursor: "pointer", link: true })).toBe(facts);
    expect(heard(facts, { kind: "found", view: 1, findings: { kind: "ended", asked: 1 } })).toBe(facts);
  });

  it("leaves what it was given as it was", () => {
    const before = hear({ kind: "title", session: 1, title: "one" });
    heard(before, { kind: "title", session: 1, title: "changed" });
    heard(before, { kind: "freed", session: 1 });
    expect(before.titles.get(1)).toBe("one");
    expect(NO_FACTS.titles.size).toBe(0);
  });
});

describe("resizesHoles — which facts send the page measuring its holes again", () => {
  it("is the cell and the scale, which size every hole, and the scroller style, whose track each gives up", () => {
    const facts: TerminalFact[] = [
      { kind: "cellMetrics", cell: { width: 16, height: 32 } },
      { kind: "scale", scale: 2 },
      { kind: "transparency", on: true },
      { kind: "scrollerStyle", style: "overlay", track: 0 },
      { kind: "title", session: 1, title: "t" },
      { kind: "fell", session: 1 },
      { kind: "freed", session: 1 },
      { kind: "hover", view: 1, cursor: "text", link: false },
    ];
    expect(facts.filter(resizesHoles).map((fact) => fact.kind)).toEqual(["cellMetrics", "scale", "scrollerStyle"]);
  });
});

describe("rootSurface — the page's root over the window's display", () => {
  it("is below once the display shows through, and opaque before and after", () => {
    expect(rootSurface(NO_FACTS)).toBeNull();
    const through = hear({ kind: "transparency", on: true });
    expect(rootSurface(through)).toBe("below");
    expect(rootSurface(heard(through, { kind: "transparency", on: false }))).toBeNull();
  });

  it("does not show through on a cell or a scale alone", () => {
    expect(rootSurface(hear({ kind: "cellMetrics", cell: { width: 16, height: 32 } }, { kind: "scale", scale: 2 }))).toBeNull();
  });
});
