// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { ListPlace } from "./useListPlace";
import { VirtualList } from "./VirtualList";
import { installResizeObserver, pinListViewport } from "./virtualGeometry.test-support";

/** Rows are 20 tall and guessed at 50: a place kept in pixels alone lands
 * beside itself. */
const MEASURED = 20;
const ESTIMATE = 50;
const rows = (from: number, to: number) => Array.from({ length: to - from }, (_, i) => `row ${from + i}`);

let root: Root;
let host: HTMLElement;
let restore: () => void;
/** The place told last. */
let told: ListPlace | null;

beforeEach(() => {
  installResizeObserver();
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  restore = pinListViewport("list", 200, 300, MEASURED);
  told = null;
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
  restore();
});

interface Shown {
  goTo?: ListPlace | null;
  revealKey?: string;
  tells?: boolean;
  keeps?: boolean;
}
const render = (items: readonly string[], { goTo = null, revealKey, tells = true, keeps }: Shown = {}) =>
  act(async () =>
    root.render(
      createElement(VirtualList<string>, {
        items,
        itemKey: (item) => item,
        estimate: ESTIMATE,
        render: (item) => createElement("span", { className: "row" }, item),
        className: "list",
        sticky: [{ className: "pinned", height: 0, render: () => null, heads: (item) => item.startsWith("head") }],
        goTo,
        goToKeeps: keeps,
        revealKey,
        ...(tells && { onPlace: (place: ListPlace) => void (told = place) }),
      }),
    ),
  );
const list = () => present(host.querySelector<HTMLElement>(".list"), "the list");
const scrolled = (top: number) =>
  act(() => {
    list().scrollTop = top;
    list().dispatchEvent(new Event("scroll"));
  });
/** A fresh list: none of its rows measured. */
const again = () => {
  act(() => root.unmount());
  root = createRoot(host);
};
/** How far above the view's top edge the row `text` starts. */
const above = (text: string) => {
  const row = present([...host.querySelectorAll<HTMLElement>(".row")].find((one) => one.textContent === text)?.parentElement, text);
  return list().scrollTop - Number(present(/translateY\((-?[\d.]+)px\)/.exec(row.style.transform), "where it is drawn")[1]);
};

describe("the place of a list", () => {
  it("is told without a scroll, and after each: the row at the top edge, how far into it, and its heading", async () => {
    await render(["head a", ...rows(0, 5), "head b", ...rows(5, 100)]);
    expect(told).toEqual({ key: "head a", by: 0, group: "head a", top: 0 });
    // Seven rows of twenty, and a part of the next.
    scrolled(147);
    expect(told).toEqual({ key: "row 5", by: 7, group: "head b", top: 147 });
  });

  it("is told after a reveal of the same commit, not from before it", async () => {
    const items = rows(0, 100);
    await render(items);
    await render(items, { revealKey: "row 50" });
    expect(told?.top).toBe(list().scrollTop);
    expect(told?.top).toBeGreaterThan(0);
  });

  it("is come back to in a list drawn anew, the pixels into the row too, however its heights were guessed", async () => {
    const place: ListPlace = { key: "row 300", by: 7, group: null, top: 6007 };
    await render(rows(0, 500), { goTo: place });
    expect(above("row 300")).toBe(7);
    expect(told).toMatchObject({ key: "row 300", by: 7 });
    // The same place is no new ask.
    scrolled(0);
    await render(rows(0, 500), { goTo: place });
    expect(list().scrollTop).toBe(0);
    await render(rows(0, 500), { goTo: { ...place } });
    expect(above("row 300")).toBe(7);
  });

  it("is come back to with no more rows kept spare than at rest: nobody scrolled that far", async () => {
    await render(rows(0, 500));
    await scrolled(20);
    await render(rows(0, 500), { goTo: { key: "row 300", by: 7, group: null, top: 6007 } });
    expect(above("row 300")).toBe(7);
    await scrolled(list().scrollTop + 1);
    // Ten and a part in view, six on each side.
    expect(host.querySelectorAll("[data-index]").length).toBeLessThanOrEqual(11 + 2 * 6);
  });

  it("is come back to deep in a row that was drawn before what it holds was read, and grows as it is gone to", async () => {
    await render(rows(0, 5), { tells: false });
    restore();
    restore = pinListViewport("list", 200, 300, 400);
    await render(rows(0, 5), { goTo: { key: "row 1", by: 300, group: null, top: 700 } });
    expect(above("row 1")).toBe(300);
    expect(told).toMatchObject({ key: "row 1", by: 300 });
  });

  it("is kept when a row comes in above it later, one held before still being drawn", async () => {
    const [first, second, ...rest] = rows(0, 6);
    restore();
    restore = pinListViewport("list", 200, 300, 400);
    // Drawn at its top first: that is where it holds a row.
    const items = [first, second, ...rest];
    await render(items);
    await render(items, { goTo: { key: "row 1", by: 300, group: null, top: 700 } });
    await render([first, "late", second, ...rest]);
    expect(above("row 1")).toBe(300);
  });

  it("is gone to over a reveal of the same commit", async () => {
    await render(rows(0, 500), { goTo: { key: "row 300", by: 7, group: null, top: 6007 }, revealKey: "row 50" });
    expect(above("row 300")).toBe(7);
  });

  it("is the offset alone once its row is gone, or stands under another heading", async () => {
    const place: ListPlace = { key: "row 5", by: 7, group: "head b", top: 127 };
    await render(["head a", ...rows(0, 5), "head b", ...rows(6, 100)], { goTo: place });
    expect(list().scrollTop).toBe(127);
    again();
    // It went to the first group's end from the second's start, and there to the top.
    await render(["head a", "row 5", ...rows(0, 5), "head b", ...rows(6, 100)], { goTo: place });
    expect(list().scrollTop).toBe(127);
  });

  it("goes as near as a list now shorter lets it, and tells of itself again", async () => {
    await render(rows(0, 12), { goTo: { key: "row 90", by: 10, group: null, top: 1810 } });
    expect(list().scrollTop).toBe(12 * MEASURED - 200);
    expect(told).toEqual({ key: "row 2", by: 0, group: null, top: 12 * MEASURED - 200 });
  });

  it("says nothing on its way there, and is let go when the person scrolls first", async () => {
    const items = rows(0, 500);
    const place: ListPlace = { key: "row 300", by: 7, group: null, top: 6007 };
    await render(items, { tells: false });
    // The page does not carry the scroll out yet.
    const held = vi.spyOn(list(), "scrollTo").mockImplementation(() => {});
    await render(items, { goTo: place });
    expect(told).toBeNull();
    act(() => void list().dispatchEvent(new Event("wheel")));
    held.mockRestore();
    await render(items, { goTo: place });
    expect([list().scrollTop, told?.key]).toEqual([0, "row 0"]);
  });

  describe("with an item it keeps", () => {
    const items = rows(0, 100);
    /** The list with `n` rows come in above row `at`. */
    const joined = (n: number, at = 8) => [...rows(0, at), ...Array.from({ length: n }, (_, i) => `late ${i}`), ...rows(at, 100)];
    /** Where it stands taken back to `top`, left there with `kept` open and
     * another, `next`, opened since, as `now` holds the rows. */
    const backTo = async (top: number, kept: string, now: readonly string[], { keeps = true, next = "row 6" } = {}) => {
      await render(items, { revealKey: kept, keeps });
      scrolled(top);
      const left = present(told, "the place it was left at");
      await render(items, { revealKey: next, keeps });
      await render(now, { revealKey: next, keeps });
      // As a browser tells of the scrolls so far, once their commit is over.
      scrolled(list().scrollTop);
      await render(now, { revealKey: kept, goTo: left, keeps });
      return list().scrollTop;
    };

    it("goes on just enough to show it whole where rows that came push it out, or a part of it", async () => {
      // Row 12 ends at 260 of the 100 to 300 in view: four more rows, and its foot is at 340.
      expect(await backTo(100, "row 12", joined(4))).toBe(140);
      expect(told?.top).toBe(140);
      again();
      // Half of it is left to see.
      restore();
      restore = pinListViewport("list", 190, 300, MEASURED);
      expect(await backTo(100, "row 12", joined(2))).toBe(110);
    });

    it("counts what is enough from the place, not from where the list stood before it was taken there", async () => {
      // Row 18 took it to 180, where row 12 shows too.
      expect(await backTo(100, "row 12", joined(4, 11), { next: "row 18" })).toBe(140);
    });

    it("moves nothing while it still shows as it did: whole, or the part there was", async () => {
      expect(await backTo(100, "row 12", joined(2))).toBe(100);
      again();
      // Ten pixels of row 14.
      expect(await backTo(90, "row 14", items)).toBe(90);
    });

    it("stays at the place when it did not show there, is gone since, or is not to be kept", async () => {
      expect(await backTo(100, "row 40", joined(4))).toBe(100);
      again();
      expect(await backTo(100, "row 12", joined(4).filter((row) => row !== "row 12"))).toBe(100);
      again();
      expect(await backTo(100, "row 12", joined(4), { keeps: false })).toBe(100);
    });
  });
});
