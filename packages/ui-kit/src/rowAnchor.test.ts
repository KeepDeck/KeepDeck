import { describe, expect, expectTypeOf, it } from "vitest";
import { anchorThatStayed, anchoredScroll, changedAfter, correctedScroll, heldScroll, inView, leftPlace, pickAnchor, type AnchorRow, type AnchorState } from "./rowAnchor";

// The anchor's CHOICE, verified directly — numbers, not pixels. The
// stand computes no geometry; the compensation half (the measured start
// over the full queue) is witnessed integratively in the browser
// suite — the full-queue lookup and the sameness invariant. The
// scenario this file exists for: a landed WORKSPACE page inserts rows
// ABOVE a watched other-row; the row's INDEX shifts by the page size,
// its KEY does not.
describe("rowAnchor — the anchor's choice", () => {
  const row = (key: string, start: number, end = start + 64): AnchorRow => ({ key, start, end });
  const view = { top: 320, height: 200 };

  it("uses the ref's null sentinel as the only unarmed state", () => {
    const armed: AnchorState = { key: "g-5", start: 332, scrollTop: 320, heard: 320 };
    expect(armed.key).toBe("g-5");
    expectTypeOf<null>().not.toExtend<AnchorState["key"]>();
  });

  it("the anchor is the first row that starts in view, by KEY — never an overscan row above", () => {
    // scrollTop 320; overscan rows at 128/192 sit ABOVE the viewport.
    const rows = [row("over-2", 128), row("over-1", 192), row("g-5", 320), row("g-6", 384)];
    expect(pickAnchor(rows, view)?.key).toBe("g-5");
    // Unsorted input: order must not matter — the decision reads
    // positions, not array order.
    expect(pickAnchor([...rows].reverse(), view)?.key).toBe("g-5");
    // Nothing visible yet (all above): no anchor.
    expect(pickAnchor([row("x", 0), row("y", 64)], view)).toBeUndefined();
    // The EMPTY map (first open, nothing measured): no anchor — the
    // live effect holds the offset and re-arms later; an unmeasured
    // window is youth, not death, and must never read as a vanished
    // key (that reading would restore the jump).
    expect(pickAnchor([], view)).toBeUndefined();
  });

  it("is the row that fills the view when none starts in it — not the one over it, nor the next below", () => {
    const rows = [row("over", 0, 100), row("long", 100, 3000), row("under", 3000)];
    expect(pickAnchor(rows, view)?.key).toBe("long");
    // Once the next one comes into view, it is that.
    expect(pickAnchor(rows, { top: 2850, height: 200 })?.key).toBe("under");
  });

  it("is in view while any of it is", () => {
    const at = (start: number, end: number) => inView({ start, end }, view);
    expect([at(0, 320), at(0, 321), at(519, 600), at(520, 600), at(0, 3000)]).toEqual([false, true, true, false, true]);
  });
});

describe("changedAfter — the item a change happened after", () => {
  it("is the heading whose group opened or shut", () => {
    expect(changedAfter(["h0", "h1", "h2"], ["h0", "h1", "r0", "r1", "h2"])).toBe("h1");
    expect(changedAfter(["h0", "h1", "r0", "r1", "h2"], ["h0", "h1", "h2"])).toBe("h1");
    // The last group opening: the rows join at the end.
    expect(changedAfter(["h0", "h1"], ["h0", "h1", "r0"])).toBe("h1");
  });

  it("is nothing when the rows part at the very top, or not at all", () => {
    expect(changedAfter(["h0", "h1"], ["r0", "h0", "h1"])).toBeNull();
    expect(changedAfter(["h0", "h1"], ["h0", "h1"])).toBeNull();
  });
});

describe("heldScroll — where a person's change leaves the list", () => {
  it("stays when the row it happened at is in view or below", () => {
    expect(heldScroll(100, 140)).toBe(100);
    expect(heldScroll(100, 100)).toBe(100);
  });

  it("comes up to the row when it was scrolled past, which then stands at the top", () => {
    expect(heldScroll(100, 60)).toBe(60);
  });
});

describe("anchoredScroll — where the list goes to keep the row in place", () => {
  const END = 10_000;
  // Seen at rest: the row 20 under the top edge, everyone agreeing.
  const seen: AnchorState = { key: "r", start: 520, scrollTop: 500, heard: 500 };

  it("goes with the row", () => {
    expect(anchoredScroll(seen, { start: 560, scrollTop: 500, heard: 500, end: END })).toBe(540);
    expect(anchoredScroll(seen, { start: 480, scrollTop: 500, heard: 500, end: END })).toBe(460);
  });

  it("stays exactly where a scroll nobody was told of yet has taken it, when the row did not move", () => {
    expect(anchoredScroll(seen, { start: 520, scrollTop: 580.25, heard: 500, end: END })).toBe(580.25);
    expect(anchoredScroll(seen, { start: 520, scrollTop: 430.75, heard: 500, end: END })).toBe(430.75);
  });

  it("goes with the row from where such a scroll has taken it", () => {
    expect(anchoredScroll(seen, { start: 560, scrollTop: 580, heard: 500, end: END })).toBe(620);
  });

  it("does not go again for what the virtualizer already corrected", () => {
    // Rows above measured 30 taller: it moved the scroll by 30 itself, and
    // 40 more landed.
    expect(anchoredScroll(seen, { start: 550, scrollTop: 530, heard: 530, end: END })).toBe(530);
    expect(anchoredScroll(seen, { start: 590, scrollTop: 530, heard: 530, end: END })).toBe(570);
  });

  it("does not count the browser pulling a shorter list up to its end as the person's scroll", () => {
    // Four rows of 20 above left; the list, 30 off its end, can now scroll
    // to 450 at most, and stands there already.
    expect(anchoredScroll(seen, { start: 440, scrollTop: 450, heard: 500, end: 450 })).toBe(420);
  });

  it("still follows a scroll to the very end", () => {
    expect(anchoredScroll(seen, { start: 520, scrollTop: 600, heard: 500, end: 600 })).toBe(600);
  });
});

describe("correctedScroll — the virtualizer's correction for a measured row", () => {
  it("moves the list by the difference from where it stands, heard of or not", () => {
    expect(correctedScroll(-30, { scrollTop: 500, heard: 500, end: 10_000 })).toBe(470);
    expect(correctedScroll(-30, { scrollTop: 580, heard: 500, end: 10_000 })).toBe(550);
  });

  it("goes by what was asked before when the box stands short of it at its end", () => {
    expect(correctedScroll(30, { scrollTop: 450, heard: 480, end: 450 })).toBe(510);
  });
});

describe("leftPlace — which rows are not where they were among the others", () => {
  const left = (before: string, after: string) => [...leftPlace([...before], [...after])].join("");

  it("is the one row moved, up or down, however far — never those it passed", () => {
    expect(left("abcdefgh", "afbcdegh")).toBe("f");
    expect(left("abcdefgh", "acdefgbh")).toBe("b");
    expect(left("abcdefgh", "habcdefg")).toBe("h");
  });

  it("is a block that moved together, and each of several moved apart", () => {
    // Not told by a row's neighbours: `c` still stands between `b` and `d`.
    expect(left("abcdefghi", "aefghibcd")).toBe("bcd");
    expect(left("abcdefghi", "hacdefgbi")).toBe("bh");
  });

  it("is a row gone, and no row for others landing or leaving around it", () => {
    expect(left("abcd", "acd")).toBe("b");
    expect(left("abcd", "xyabzcdw")).toBe("");
    expect(left("abcd", "abcd")).toBe("");
    expect(left("", "ab")).toBe("");
    expect(left("ab", "")).toBe("ab");
    // One moved while others land and leave.
    expect(left("abcdef", "xebyc")).toBe("adef");
  });
});

describe("anchorThatStayed — what is held once the anchor was moved", () => {
  const rows: AnchorRow[] = ["over", "a", "b", "c", "d"].map((key, at) => ({ key, start: 280 + at * 50, end: 330 + at * 50 }));
  // `a`, at 330, is the first to start in a view of 150 from 320.
  const anchor: AnchorState = { key: "a", start: 330, scrollTop: 320, heard: 318 };
  const held = (...left: string[]) => anchorThatStayed(anchor, rows, 150, new Set(left));

  it("is the anchor, one that stayed", () => {
    expect(held()).toBe(anchor);
    expect(held("b", "over")).toBe(anchor);
  });

  it("is the first row in view that stayed, as it stood beside the anchor", () => {
    expect(held("a")).toEqual({ ...anchor, key: "b", start: 380 });
    expect(held("a", "b")).toEqual({ ...anchor, key: "c", start: 430 });
    // The anchor was last seen 7 further than it was drawn: so was the other.
    expect(anchorThatStayed({ ...anchor, start: 337 }, rows, 150, new Set(["a"]))).toMatchObject({ key: "b", start: 387 });
  });

  it("is the anchor when all in view went with it: what was read is followed", () => {
    // `d` starts at 480, out of view.
    expect(held("a", "b", "c", "over")).toBe(anchor);
  });
});
