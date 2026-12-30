// @vitest-environment happy-dom
import { act, createElement, createRef, useLayoutEffect } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FOLD_MOTION_MS } from "./useFoldMotion";
import { headingAt } from "./listHeading";
import type { ListPlace } from "./useListPlace";
import { VirtualList } from "./VirtualList";
import { useRowWindow, type RowWindow } from "./useRowWindow";
import { installResizeObserver, pinListViewport } from "./virtualGeometry.test-support";
import { present } from "@keepdeck/plugin-api/testing";
import { elementOf, FakeMediaQueryList } from "./testDom.test-support";

const ROW = 20;
const items = Array.from({ length: 500 }, (_, i) => `row ${i}`);

/** A fold plays out on requestAnimationFrame, timed by its frames: on a faked
 * clock a group's tests play it by time instead of sleeping through it. */
function onFakeFrames() {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ["requestAnimationFrame", "cancelAnimationFrame", "performance", "setTimeout", "clearTimeout"] });
  });
  afterEach(() => {
    vi.useRealTimers();
  });
}

/** Frames of the clock, by time. */
async function frames(ms: number) {
  await act(async () => {
    vi.advanceTimersByTime(ms);
  });
}

/** A fold's whole play and a few frames over: a case that reads after it
 * reads where the fold ENDS, not a moment of it. */
const playedOut = () => frames(FOLD_MOTION_MS + 40);

describe("VirtualList", () => {
  let root: Root;
  let host: HTMLElement;
  let restore: () => void = () => {};

  beforeEach(() => {
    installResizeObserver();
    document.body.innerHTML = "<div id='host'></div>";
    host = present(document.getElementById("host"), "the #host element");
    root = createRoot(host);
  });

  afterEach(() => {
    act(() => root.unmount());
    restore();
  });

  const render = (onReachEnd?: () => void, list: readonly string[] = items) =>
    act(() =>
      root.render(
        createElement(VirtualList<string>, {
          items: list,
          itemKey: (item) => item,
          estimate: () => ROW,
          render: (item) => createElement("span", { className: "row" }, item),
          className: "list",
          role: "list",
          onReachEnd,
        }),
      ),
    );

  it("measures its drawn rows in the commit that lays them out anew, and leaves them to their observer in any other", () => {
    const few = items.slice(0, 5);
    const renderLaid = (layoutKey: boolean) =>
      act(() => root.render(createElement(VirtualList<string>, { items: few, itemKey: (item) => item, estimate: () => ROW, render: (item) => createElement("span", null, item), className: "list", layoutKey })));
    const second = () => present(host.querySelector<HTMLElement>('[data-index="1"]'), "the second row").style.transform;
    restore = pinListViewport("list", 400, 300, ROW);
    renderLaid(false);
    restore();
    // Taller now, and the observer, as in a browser, has not said so yet.
    restore = pinListViewport("list", 400, 300, 50);
    renderLaid(false);
    expect(second()).toBe(`translateY(${ROW}px)`);
    renderLaid(true);
    expect(second()).toBe("translateY(50px)");
  });

  it("keeps the row being read in its place when a row over it shrinks and the next one grows in one turn of the layout", () => {
    const heights = [150, 300, 100, 100, 100, 100, 100, 100];
    const few = items.slice(0, heights.length);
    const renderLaid = (layoutKey: boolean) =>
      act(() => root.render(createElement(VirtualList<string>, { items: few, itemKey: (item) => item, estimate: () => ROW, render: (item) => createElement("span", null, item), className: "list", layoutKey })));
    restore = pinListViewport("list", 200, 300, ROW);
    // Each row as tall as its own number says.
    const pinned = Element.prototype.getBoundingClientRect;
    Element.prototype.getBoundingClientRect = function (this: Element) {
      const index = this.getAttribute("data-index");
      const { x, y, width, height } = pinned.call(this);
      return new DOMRect(x, y, width, index === null ? height : heights[Number(index)]);
    };
    renderLaid(false);
    const list = present(host.querySelector<HTMLElement>(".list"), "the .list element");
    act(() => {
      list.scrollTop = 500;
      list.dispatchEvent(new Event("scroll"));
    });
    heights.splice(0, 2, 50, 490);
    renderLaid(true);
    // The third row, read from 50 down, starts at 540 now.
    expect(list.scrollTop).toBe(590);
  });

  it("lays out the tail once when the whole mounted window changes height", () => {
    const many = Array.from({ length: 60_000 }, (_, i) => String(i));
    let reads = 0;
    const keyOf = (item: string) => {
      reads++;
      return item;
    };
    const draw = (layoutKey: boolean) => act(() => root.render(
      <VirtualList items={many} itemKey={keyOf} estimate={ROW} className="list"
        layoutKey={layoutKey} render={(item) => item} />,
    ));
    restore = pinListViewport("list", 400, 800, ROW);
    draw(false);
    const list = elementOf(host, ".list", HTMLElement);
    act(() => {
      list.scrollTop = 100 * ROW + 5;
      list.dispatchEvent(new Event("scroll"));
    });
    restore();
    restore = pinListViewport("list", 400, 800, ROW * 2);
    reads = 0;
    draw(true);
    // Six mounted rows before the visible one grew. The partly visible
    // row itself must grow below the reading position.
    expect(list.scrollTop).toBe(106 * ROW + 5);
    expect(reads).toBeLessThan(2 * many.length);
  });

  it("reuses the fold layout across scrolling but refreshes it even when measured heights cancel out", () => {
    restore = pinListViewport("list", 200, 300, ROW);
    const scrollRef = createRef<HTMLDivElement>();
    const keyOf = (item: string) => item;
    let current: RowWindow;
    function Rows({ rows }: { rows: readonly string[] }) {
      const view = useRowWindow({ rows, keyOf, scrollRef, estimate: ROW });
      useLayoutEffect(() => {
        current = view;
      });
      return createElement("div", { ref: scrollRef, className: "list" },
        view.items.map(({ index }) => createElement("div", { key: index, "data-index": index })));
    }
    const layout = () => current.readLayout();
    act(() => root.render(createElement(Rows, { rows: items })));
    const before = layout();
    const list = present(scrollRef.current, "the list");
    act(() => {
      list.scrollTop = 100 * ROW;
      list.dispatchEvent(new Event("scroll"));
    });
    expect(layout()).toBe(before);

    for (const [index, height] of [[101, ROW + 5], [102, ROW - 5]]) {
      const row = elementOf(list, `[data-index="${index}"]`, HTMLElement);
      row.getBoundingClientRect = () => new DOMRect(0, 0, 300, height);
    }
    act(() => {
      current.measureDrawn();
      // The fold can read the new positions before the next render.
      const after = layout();
      expect(after.total).toBe(before.total);
      expect(after.rows[102].start).toBe(102 * ROW + 5);
      expect(after.rows[102].end).toBe(before.rows[102].end);
    });
    expect(before.rows[102].start).toBe(102 * ROW);

    act(() => root.render(createElement(Rows, { rows: ["new", ...items.slice(1)] })));
    expect(layout().rows[0].key).toBe("new");
  });

  it("mounts only the rows in view and a few beyond, over a spacer the height of all", () => {
    restore = pinListViewport("list", 200, 300, ROW);
    render();
    const rows = host.querySelectorAll(".row");
    // Ten fit the viewport; the overscan adds a handful — never the 500.
    expect(rows.length).toBeGreaterThanOrEqual(10);
    expect(rows.length).toBeLessThan(40);
    expect(rows[0].textContent).toBe("row 0");
    const spacer = elementOf(host, ".list > div", HTMLElement);
    expect(spacer.style.height).toBe(`${500 * ROW}px`);
  });

  it("says when the end is in the window — at once for a list shorter than its viewport", () => {
    restore = pinListViewport("list", 200, 300, ROW);
    const onReachEnd = vi.fn();
    render(onReachEnd, items.slice(0, 5));
    expect(onReachEnd).toHaveBeenCalledTimes(1);
  });

  it("keeps quiet about the end while it is out of the window", () => {
    restore = pinListViewport("list", 200, 300, ROW);
    const onReachEnd = vi.fn();
    render(onReachEnd);
    expect(onReachEnd).not.toHaveBeenCalled();
  });

  it("is a ul/li list for a consumer whose stylesheet and readers expect one", () => {
    restore = pinListViewport("list", 200, 300, ROW);
    act(() =>
      root.render(
        createElement(VirtualList<string>, {
          items: items.slice(0, 3),
          itemKey: (item) => item,
          estimate: () => ROW,
          render: (item) => createElement("span", { className: "row" }, item),
          className: "list",
          ariaLabel: "Things",
          spacer: { as: "ul", className: "list__spacer" },
          item: { as: "li", className: "list__item" },
        }),
      ),
    );
    const spacer = elementOf(host, ".list > ul.list__spacer", HTMLElement);
    expect(spacer).toBeTruthy();
    // Named where a reader meets the list — the ul, not the generic box.
    expect(spacer.getAttribute("aria-label")).toBe("Things");
    expect(present(host.querySelector(".list"), "the .list element").hasAttribute("aria-label")).toBe(false);
    expect(spacer.style.height).toBe(`${3 * ROW}px`);
    expect(host.querySelectorAll("ul.list__spacer > li.list__item > .row").length).toBe(3);
  });

  describe("the rows kept beyond the edges", () => {
    onFakeFrames();
    const VIEW = 200;
    const list = () => elementOf(host, ".list", HTMLElement);
    const at = (row: Element) => Number(present(row.closest("[data-index]"), "the row's item").getAttribute("data-index"));
    /** The rows mounted above the view and below it. */
    const spare = () => {
      const indexes = [...host.querySelectorAll(".row")].map(at);
      const first = Math.floor(list().scrollTop / ROW);
      const last = Math.ceil((list().scrollTop + VIEW) / ROW) - 1;
      return { above: indexes.filter((index) => index < first).length, below: indexes.filter((index) => index > last).length };
    };
    /** A scroll the browser reports every 16 ms. */
    const scroll = (step: number, steps: number) => {
      for (let i = 0; i < steps; i++) {
        act(() => {
          vi.advanceTimersByTime(16);
          list().scrollTop += step;
          list().dispatchEvent(new Event("scroll"));
        });
      }
    };
    const few = (count: number) => expect(count).toBeLessThanOrEqual(7);

    const renderKept = (over: Partial<Parameters<typeof VirtualList<string>>[0]> = {}) =>
      act(() =>
        root.render(
          createElement(VirtualList<string>, {
            items,
            itemKey: (item) => item,
            estimate: ROW,
            render: (item) => createElement("span", { className: "row" }, item),
            className: "list",
            ...over,
          }),
        ),
      );

    beforeEach(() => {
      restore = pinListViewport("list", VIEW, 300, ROW);
    });

    it("grow with a fast scroll and are few again once it stops", () => {
      renderKept();
      scroll(5, 20);
      few(spare().below);
      scroll(240, 12);
      expect(spare().below).toBeGreaterThanOrEqual(19);
      expect(spare().above).toBeGreaterThanOrEqual(19);
      // Slower, and still the same scroll: none is dropped to be mounted again.
      scroll(5, 5);
      expect(spare().below).toBeGreaterThanOrEqual(19);
      act(() => void vi.advanceTimersByTime(400));
      few(spare().below);
      few(spare().above);
    });

    it("do not grow for rows landing above the one being read", () => {
      renderKept();
      scroll(5, 40);
      const landed = Array.from({ length: 100 }, (_, i) => `landed ${i}`);
      renderKept({ items: [...landed, ...items] });
      expect(list().scrollTop).toBeGreaterThan(100 * ROW);
      scroll(5, 3);
      few(spare().below);
    });

    it("do not grow for a row brought into view", () => {
      renderKept({ revealKey: "row 0" });
      scroll(5, 5);
      renderKept({ revealKey: "row 300" });
      expect(list().scrollTop).toBeGreaterThan(200 * ROW);
      scroll(5, 3);
      few(spare().below);
    });
  });

  it("says each li its place in the whole list, wherever it is scrolled", () => {
    restore = pinListViewport("list", 200, 300, ROW);
    act(() =>
      root.render(
        createElement(VirtualList<string>, {
          items,
          itemKey: (item) => item,
          estimate: () => ROW,
          render: (item) => item,
          className: "list",
          spacer: { as: "ul" },
          item: { as: "li" },
          revealKey: "row 30",
        }),
      ),
    );
    act(() => void present(host.querySelector(".list"), "the list").dispatchEvent(new Event("scroll")));
    const row = present([...host.querySelectorAll("li")].find((li) => li.textContent === "row 30"), "row 30");
    expect([row.getAttribute("aria-posinset"), row.getAttribute("aria-setsize")]).toEqual(["31", "500"]);
  });

  describe("the item given the keyboard (focusItem)", () => {
    const onItemFocused = vi.fn();
    const renderFocusing = (key: string | null, list: readonly string[] = items) =>
      act(() =>
        root.render(
          createElement(VirtualList<string>, {
            items: list,
            itemKey: (item) => item,
            estimate: () => ROW,
            render: (item) => createElement("div", null, createElement("button", null, "fold"), createElement("button", { "data-item-focus": true }, item)),
            className: "list",
            focusItem: key === null ? null : { key, how: {} },
            onItemFocused,
          }),
        ),
      );

    it("brings a row that is not on the page into view, then focuses its own control, and says so", () => {
      restore = pinListViewport("list", 200, 300, ROW);
      renderFocusing(null);
      onItemFocused.mockClear();
      renderFocusing("row 90");
      act(() => void present(host.querySelector(".list"), "the list").dispatchEvent(new Event("scroll")));
      expect(document.activeElement?.textContent).toBe("row 90");
      expect(onItemFocused).toHaveBeenCalled();
    });

    it("lets go of an item the list does not have", () => {
      restore = pinListViewport("list", 200, 300, ROW);
      onItemFocused.mockClear();
      renderFocusing("row 900");
      expect(onItemFocused).toHaveBeenCalled();
      expect(document.activeElement).toBe(document.body);
    });
  });

  describe("the item kept in view (revealKey)", () => {
    const renderRevealing = (revealKey: string | null, list: readonly string[] = items, revealNth?: number, revealStays?: boolean) =>
      act(() =>
        root.render(
          createElement(VirtualList<string>, {
            items: list,
            itemKey: (item) => item,
            estimate: () => ROW,
            render: (item) => createElement("span", { className: "row" }, item),
            className: "list",
            revealKey,
            revealNth,
            revealStays,
          }),
        ),
      );
    const list = () => present(host.querySelector<HTMLElement>(".list"), "the .list element");
    // The scroll event a browser sends after a script scrolls — happy-dom
    // sends none, and the list learns where it stands from that event.
    const scrolled = () => act(() => void list().dispatchEvent(new Event("scroll")));

    it("shows the same item again when it is asked for once more, and not on a render between", () => {
      restore = pinListViewport("list", 200, 300, ROW);
      renderRevealing("row 30", items, 1);
      const shown = list().scrollTop;
      act(() => void (list().scrollTop = 0));
      scrolled();
      renderRevealing("row 30", [...items], 1);
      expect(list().scrollTop).toBe(0);
      renderRevealing("row 30", items, 2);
      expect(list().scrollTop).toBe(shown);
    });

    it("stays where it is when the change says so, then too when it no longer does; drawn anew it shows the item", () => {
      restore = pinListViewport("list", 200, 300, ROW);
      const from = 12 * ROW;
      renderRevealing("row 5");
      act(() => void (list().scrollTop = from));
      scrolled();
      renderRevealing("row 30", items, undefined, true);
      expect(list().scrollTop).toBe(from);
      renderRevealing("row 30");
      expect(list().scrollTop).toBe(from);
      renderRevealing("row 31");
      const shown = list().scrollTop;
      expect(shown).toBe(32 * ROW - 200);

      act(() => root.unmount());
      root = createRoot(host);
      renderRevealing("row 31", items, undefined, true);
      expect(list().scrollTop).toBe(shown);
    });

    it("scrolls just enough to show it when it changes — to the foot from above, to the top from below", () => {
      restore = pinListViewport("list", 200, 300, ROW);
      renderRevealing(null);
      renderRevealing("row 30");
      // Row 30 ends at 31 rows; a ten-row box shows it at its foot.
      expect(list().scrollTop).toBe(31 * ROW - 200);
      scrolled();
      renderRevealing("row 5");
      expect(list().scrollTop).toBe(5 * ROW);
    });

    it("moves nothing for an item in view of the list as it stands, though it grew in the same render", () => {
      restore = pinListViewport("list", ROW, 300, ROW);
      renderRevealing(null, items.slice(0, 1));
      restore();
      restore = pinListViewport("list", 200, 300, ROW);
      renderRevealing("row 3");
      expect(elementOf(host, ".list", HTMLElement).scrollTop).toBe(0);
    });

    it("reveals upward to just below a pinned heading, never under it, and is not let under it by the renders after", async () => {
      restore = pinListViewport("list", 200, 300, ROW);
      const renderPinned = (revealKey: string | null) =>
        act(() =>
          root.render(
            createElement(VirtualList<string>, {
              items,
              itemKey: (item) => item,
              estimate: () => ROW,
              render: (item) => createElement("span", { className: "row" }, item),
              className: "list",
              revealKey,
              sticky: [{ className: "pinned", height: 30, render: () => "pinned", heads: () => false }],
            }),
          ),
        );
      renderPinned(null);
      renderPinned("row 30");
      scrolled();
      renderPinned("row 20");
      // Row 20 starts at 400; the heading covers the box's top 30px.
      expect(list().scrollTop).toBe(20 * ROW - 30);
      // The virtualizer looks again on the next frames where it brought it.
      scrolled();
      renderPinned("row 20");
      for (let frame = 0; frame < 3; frame++) await act(() => new Promise<void>((resolve) => requestAnimationFrame(() => resolve())));
      expect(list().scrollTop).toBe(20 * ROW - 30);
    });

    it("keeps in view an item revealed after another ahead of the scroll event, when the rows come again unchanged", () => {
      restore = pinListViewport("list", 200, 300, ROW);
      renderRevealing("row 9");
      scrolled();
      renderRevealing("row 10");
      renderRevealing("row 11");
      const shown = 12 * ROW - 200;
      expect(list().scrollTop).toBe(shown);
      renderRevealing("row 11", [...items]);
      expect(list().scrollTop).toBe(shown);
    });

    it("leaves the scroll alone for an item already in view", () => {
      restore = pinListViewport("list", 200, 300, ROW);
      renderRevealing("row 3");
      expect(list().scrollTop).toBe(0);
    });

    it("does not pull the list back on a render the key took no part in", async () => {
      restore = pinListViewport("list", 200, 300, ROW);
      renderRevealing("row 3");
      // The virtualizer sees a reveal home on the next frame; the person
      // scrolls after it.
      await act(() => new Promise<void>((resolve) => requestAnimationFrame(() => resolve())));
      await act(async () => {
        list().scrollTop = 100 * ROW;
        list().dispatchEvent(new Event("scroll"));
      });
      renderRevealing("row 3", [...items]);
      expect(list().scrollTop).toBe(100 * ROW);
    });
  });

  describe("a list that grows at its foot (followEnd)", () => {
    onFakeFrames();
    const thread = Array.from({ length: 30 }, (_, i) => `row ${i}`);
    const onFootChange = vi.fn<(atFoot: boolean) => void>();
    const told = () => onFootChange.mock.calls.map(([atFoot]) => atFoot);
    beforeEach(() => onFootChange.mockClear());
    const renderThread = (list: readonly string[], easeKey?: unknown, followEnd = true) =>
      act(() =>
        root.render(
          createElement(VirtualList<string>, {
            items: list,
            itemKey: (item) => item,
            estimate: () => ROW,
            render: (item) => createElement("span", { className: "row" }, item),
            className: "list",
            followEnd,
            onFootChange,
            easeKey,
          }),
        ),
      );
    const list = () => present(host.querySelector<HTMLElement>(".list"), "the .list element");
    const scrollTo = (top: number) =>
      act(() => {
        list().scrollTop = top;
        list().dispatchEvent(new Event("scroll"));
      });

    it("keeps the newest row in sight while the view stands at the end", () => {
      restore = pinListViewport("list", 200, 300, ROW);
      renderThread(thread);
      scrollTo(30 * ROW - 200);
      renderThread([...thread, "row 30"]);
      expect(list().scrollTop).toBe(31 * ROW - 200);
    });

    it("moves nothing for a view scrolled away from the end — nor at the first paint", () => {
      restore = pinListViewport("list", 200, 300, ROW);
      renderThread(thread);
      expect(list().scrollTop).toBe(0);
      scrollTo(5 * ROW);
      renderThread([...thread, "row 30"]);
      expect(list().scrollTop).toBe(5 * ROW);
    });

    it("never follows a flag older than the layout: rows measured taller than their guess grew the list unscrolled", () => {
      // Guessed 20 tall, measured 60: at mount the guess fits the box, the measure does not.
      restore = pinListViewport("list", 200, 300, 60);
      const few = thread.slice(0, 5);
      renderThread(few);
      expect(list().scrollTop).toBe(0);
      // Neither the same rows drawn again nor one more may jump to the foot.
      renderThread([...few]);
      expect(list().scrollTop).toBe(0);
      renderThread(thread.slice(0, 6));
      expect(list().scrollTop).toBe(0);
    });

    it("leaves the person's own change where the fold holds it — and there, on the next render after it played", async () => {
      restore = pinListViewport("list", 200, 300, ROW);
      const token = {};
      renderThread(thread, token);
      scrollTo(30 * ROW - 200);
      const opened = {};
      const grown = [...thread, "row 30", "row 31", "row 32", "row 33", "row 34", "row 35", "row 36", "row 37", "row 38", "row 39"];
      renderThread(grown, opened);
      // The fold plays out: the list grows under the view, no scroll event.
      await playedOut();
      const held = list().scrollTop;
      expect(list().scrollHeight).toBe(40 * ROW);
      renderThread([...grown], opened);
      expect(list().scrollTop).toBe(held);
    });

    it("says it is at its foot once when all its rows are in view", () => {
      restore = pinListViewport("list", 200, 300, ROW);
      renderThread(thread.slice(0, 5));
      renderThread(thread.slice(0, 5));
      expect(told()).toEqual([true]);
    });

    it("says when the view leaves the foot and when it is back, not each scroll between", () => {
      restore = pinListViewport("list", 200, 300, ROW);
      renderThread(thread);
      scrollTo(30 * ROW - 200);
      onFootChange.mockClear();
      for (const top of [200, 100, 30 * ROW - 200]) scrollTo(top);
      expect(told()).toEqual([false, true]);
    });

    it("does not say it left the foot while a row it followed is still being measured", () => {
      // Guessed 20 tall, measured 60: the foot runs away from the view.
      restore = pinListViewport("list", 200, 300, 60);
      renderThread(thread);
      scrollTo(list().scrollHeight - 200);
      scrollTo(list().scrollHeight - 200);
      onFootChange.mockClear();
      renderThread([...thread, "row 30"]);
      renderThread([...thread, "row 30"]);
      expect(told()).toEqual([]);
    });

    it("says nothing of its foot while it does not follow", () => {
      restore = pinListViewport("list", 200, 300, ROW);
      renderThread(thread, undefined, false);
      scrollTo(30 * ROW - 200);
      scrollTo(0);
      expect(told()).toEqual([]);
    });

    it("follows nothing once the list stops following", () => {
      restore = pinListViewport("list", 200, 300, ROW);
      renderThread(thread);
      scrollTo(30 * ROW - 200);
      renderThread([...thread, "row 30"], undefined, false);
      expect(list().scrollTop).toBe(30 * ROW - 200);
    });

    it("lets go of the foot when the person scrolls up after a follow", () => {
      restore = pinListViewport("list", 200, 300, ROW);
      renderThread(thread);
      scrollTo(30 * ROW - 200);
      renderThread([...thread, "row 30"]);
      scrollTo(10 * ROW);
      renderThread([...thread, "row 30", "row 31"]);
      expect(list().scrollTop).toBe(10 * ROW);
    });

    it("lets go of the foot when the person opens a fold there: they read what it opened", async () => {
      restore = pinListViewport("list", 200, 300, ROW);
      const shut = {};
      renderThread(thread, shut);
      scrollTo(30 * ROW - 200);
      const once = [...thread, "row 30"];
      renderThread(once, shut);
      // The person opens a fold at the foot; it plays out.
      const open = {};
      const opened = [...once, ...Array.from({ length: 10 }, (_, i) => `row ${31 + i}`)];
      renderThread(opened, open);
      // Played out: mid-play the fold itself holds the view, and the row
      // below would pass for the foot let go.
      await playedOut();
      const reading = list().scrollTop;
      // A row arrives from someone else: the view stays on what they read.
      renderThread([...opened, "row 41"], open);
      expect(list().scrollTop).toBe(reading);
    });

    it("lets go of the foot on a slow scroll up, a pixel at a time", () => {
      restore = pinListViewport("list", 200, 300, ROW);
      renderThread(thread);
      scrollTo(30 * ROW - 200);
      renderThread([...thread, "row 30"]);
      const foot = list().scrollTop;
      for (let step = 1; step <= 30; step++) scrollTo(foot - step);
      renderThread([...thread, "row 30", "row 31"]);
      expect(list().scrollTop).toBe(foot - 30);
    });

    it("keeps no hold through a spell of not following: back on, it follows from where the view is", () => {
      restore = pinListViewport("list", 200, 300, ROW);
      renderThread(thread);
      scrollTo(30 * ROW - 200);
      const once = [...thread, "row 30"];
      renderThread(once);
      scrollTo(31 * ROW - 200);
      renderThread(once, undefined, false);
      scrollTo(5 * ROW);
      renderThread(once, undefined, true);
      renderThread([...once, "row 31"]);
      expect(list().scrollTop).toBe(5 * ROW);
    });

    it("keeps no foot through a spell of not following, even when rows arrive meanwhile", () => {
      restore = pinListViewport("list", 200, 300, ROW);
      renderThread(thread);
      scrollTo(30 * ROW - 200);
      const once = [...thread, "row 30"];
      renderThread(once);
      scrollTo(31 * ROW - 200);
      renderThread(once, undefined, false);
      scrollTo(5 * ROW);
      // A row arrives while it does not follow; then it follows again with those rows.
      const twice = [...once, "row 31"];
      renderThread(twice, undefined, false);
      renderThread(twice, undefined, true);
      expect(list().scrollTop).toBe(5 * ROW);
      renderThread([...twice, "row 32"]);
      expect(list().scrollTop).toBe(5 * ROW);
    });

    it("follows a second row arriving while the first is still measured toward the foot", () => {
      // Guessed 20 tall, measured 100: the first follow lands short of the real foot.
      restore = pinListViewport("list", 200, 300, 100);
      const few = thread.slice(0, 3);
      renderThread(few);
      scrollTo(list().scrollHeight - 200);
      renderThread([...few, "row 3"]);
      const first = list().scrollTop;
      renderThread([...few, "row 3", "row 4"]);
      expect(list().scrollTop).toBeGreaterThan(first);
    });

    it("never moves the view while the person's own fold plays out", async () => {
      restore = pinListViewport("list", 200, 300, ROW);
      renderThread(thread, {});
      scrollTo(30 * ROW - 200);
      const grown = [...thread, ...Array.from({ length: 10 }, (_, i) => `row ${30 + i}`)];
      renderThread(grown, {});
      const seen = [list().scrollTop];
      for (const wait of [80, 160, 400]) {
        await frames(wait);
        seen.push(list().scrollTop);
      }
      expect(new Set(seen).size).toBe(1);
    });

    it("leaves the person's own change where the fold holds it", () => {
      restore = pinListViewport("list", 200, 300, ROW);
      const token = {};
      renderThread(thread, token);
      scrollTo(30 * ROW - 200);
      renderThread([...thread, "row 30", "row 31"], {});
      // The fold holds the place the person acted at.
      expect(list().scrollTop).toBe(30 * ROW - 200);
    });
  });

  describe("the keyboard's place when a focused row scrolls out", () => {
    const renderButtons = () =>
      act(() =>
        root.render(
          createElement(VirtualList<string>, {
            items,
            itemKey: (item) => item,
            estimate: () => ROW,
            render: (item) => createElement("button", { className: "row" }, item),
            className: "list",
          }),
        ),
      );
    const list = () => present(host.querySelector<HTMLElement>(".list"), "the .list element");
    const scrollFar = async () => {
      await act(async () => {
        list().scrollTop = 400 * ROW;
        list().dispatchEvent(new Event("scroll"));
      });
      // The observer reports the removal in a microtask.
      await act(async () => {});
    };

    it("lands focus on the list when the focused row unmounts, so the next Tab enters a mounted row", async () => {
      restore = pinListViewport("list", 200, 300, ROW);
      renderButtons();
      const first = present(host.querySelector<HTMLButtonElement>(".row"), "the .row element");
      act(() => first.focus());
      expect(document.activeElement).toBe(first);
      await scrollFar();
      expect(first.isConnected).toBe(false);
      expect(document.activeElement).toBe(list());
      // By a script alone, and marked for the style, which draws it no ring.
      expect([list().matches("[data-handoff]"), list().tabIndex]).toEqual([true, -1]);
    });

    it("hands focus to a moved list even while the original window has a focused field", async () => {
      restore = pinListViewport("list", 200, 300, ROW);
      const frame = document.body.appendChild(document.createElement("iframe"));
      const other = present(frame.contentDocument, "other document");
      const field = document.body.appendChild(document.createElement("textarea"));
      renderButtons();
      other.body.append(host);
      try {
        act(() => field.focus());
        act(() => present(host.querySelector<HTMLButtonElement>(".row"), "first row").focus());
        await scrollFar();
        expect(other.activeElement).toBe(list());
        expect(document.activeElement).toBe(field);
      } finally {
        document.body.append(host);
        field.remove();
        frame.remove();
      }
    });

    it("takes nothing when no row was focused — a plain scroll is not a handoff", async () => {
      restore = pinListViewport("list", 200, 300, ROW);
      renderButtons();
      await scrollFar();
      expect(document.activeElement).toBe(document.body);
    });

    it("does not take focus the person moved out of the list", async () => {
      restore = pinListViewport("list", 200, 300, ROW);
      const outside = document.body.appendChild(document.createElement("button"));
      renderButtons();
      act(() => present(host.querySelector<HTMLButtonElement>(".row"), "the .row element").focus());
      act(() => outside.focus());
      await scrollFar();
      expect(document.activeElement).toBe(outside);
    });

    it("does not take focus that went elsewhere even when the list never heard it go", async () => {
      restore = pinListViewport("list", 200, 300, ROW);
      const outside = document.body.appendChild(document.createElement("button"));
      renderButtons();
      act(() => present(host.querySelector<HTMLButtonElement>(".row"), "the .row element").focus());
      // A departure whose focusout the list does not see (another browsing
      // context reports no target): the memory stays, and only the
      // browser's own answer — focus is not on <body> — keeps the list off.
      const swallow = (e: Event) => e.stopPropagation();
      document.addEventListener("focusout", swallow, true);
      act(() => outside.focus());
      document.removeEventListener("focusout", swallow, true);
      await scrollFar();
      expect(document.activeElement).toBe(outside);
    });
  });
});

describe("VirtualList's measured heights", () => {
  // Rows measure 20 but are estimated at 50: a row still placed at the
  // estimate shows as a gap under a 20-pixel row.
  const MEASURED = 20;
  const ESTIMATE = 50;
  let root: Root;
  let host: HTMLElement;
  let restore: () => void = () => {};

  beforeEach(() => {
    installResizeObserver();
    document.body.innerHTML = "<div id='host'></div>";
    host = present(document.getElementById("host"), "the #host element");
    root = createRoot(host);
    restore = pinListViewport("list", 200, 300, MEASURED);
  });

  afterEach(() => {
    act(() => root.unmount());
    restore();
  });

  const render = (list: readonly string[], itemKey = (item: string) => item) =>
    act(() =>
      root.render(
        createElement(VirtualList<string>, {
          items: list,
          itemKey,
          estimate: ESTIMATE,
          render: (item) => createElement("span", { className: "row" }, item),
          className: "list",
        }),
      ),
    );
  const list = () => present(host.querySelector<HTMLElement>(".list"), "the .list element");
  /** Each mounted row's top, by its text. */
  const tops = () =>
    new Map(
      [...host.querySelectorAll<HTMLElement>(".list > div > div")].map((item) => [
        present(item.textContent, "the textContent of item"),
        Number(present(/translateY\((-?[\d.]+)px\)/.exec(item.style.transform), "the regex match")[1]),
      ]),
    );

  it("keeps them when rows land above the one being read", async () => {
    render(items);
    await act(async () => {
      list().scrollTop = 10 * MEASURED;
      list().dispatchEvent(new Event("scroll"));
    });
    const before = tops();
    const anchor = present(before.get("row 10"), "the entry for \"row 10\"") - list().scrollTop;

    // A row lands at the top: the list holds row 10 where it was — and the
    // rows in view keep the heights they measured, rather than falling back
    // to the estimate and opening a gap under every one of them.
    render(["new row", ...items]);
    await act(async () => {});

    const after = tops();
    expect(present(after.get("row 10"), "the entry for \"row 10\"") - list().scrollTop).toBe(anchor);
    for (let i = 10; i < 15; i++) {
      expect(present(after.get(`row ${i + 1}`), "the entry for `row ${i + 1}`") - present(after.get(`row ${i}`), "the entry for `row ${i}`")).toBe(MEASURED);
    }
  });

  it("holds the row being read when the rows landing above it are measured in the same commit", async () => {
    // At the very top, the landed rows mount in the window and report their
    // real height before the anchoring runs. The anchoring must place the
    // row by those heights, not by the estimate it painted with a moment
    // earlier — or the row it holds lands a height difference per landed
    // row off its place.
    render(items);
    const anchor = present(tops().get("row 0"), "the entry for \"row 0\"") - list().scrollTop;
    const landed = Array.from({ length: 5 }, (_, i) => `new ${i}`);

    render([...landed, ...items]);
    await act(async () => {});

    expect(present(tops().get("row 0"), "the entry for \"row 0\"") - list().scrollTop).toBe(anchor);
  });

  it("holds a row taller than the view, read in its middle, when a row lands above it under one still drawn", async () => {
    restore();
    restore = pinListViewport("list", 200, 300, 500);
    render(items);
    await scrollTo(2 * 500 + 150);
    // Drawn past the view, and it stays where it is.
    expect(tops().get("row 0")).toBe(0);
    render(["row 0", "new row", ...items.slice(1)]);
    await act(async () => {});
    expect(list().scrollTop - present(tops().get("row 2"), "the entry for \"row 2\"")).toBe(150);
  });

  /** A scroll, as a browser makes it: the offset moves and a scroll
   * event fires. */
  const scrollTo = async (top: number) => {
    await act(async () => {
      list().scrollTop = top;
      list().dispatchEvent(new Event("scroll"));
    });
  };
  // 205 → 212 moves neither the first nor the last row of the window
  // (rows are 20 tall, the viewport 200): the list does NOT re-render for
  // it, so arming never runs — the condition the bug lived in.
  const ARMED_AT = 205;
  const READ_AT = 212;

  it("leaves the scroll alone when the rows come again unchanged — no yank back", async () => {
    // The reported bug: a consumer hands a NEW array with the same rows
    // (git's changes list is rebuilt every render; a board column on any
    // tick) while the person has scrolled since the anchor was armed.
    // Nothing landed above, so nothing may move.
    render(items);
    await scrollTo(ARMED_AT);
    await scrollTo(READ_AT);
    render([...items]);
    await act(async () => {});
    expect(list().scrollTop).toBe(READ_AT);
  });

  it("does not scan the intervening rows when scrolling to a distant anchor", async () => {
    restore();
    restore = pinListViewport("list", 200, 300, ESTIMATE);
    const read = new Set<string>();
    render(items, (item) => {
      read.add(item);
      return item;
    });
    read.clear();
    await scrollTo(300 * ESTIMATE + 5);
    await scrollTo(list().scrollTop + 1);
    expect(tops().has("row 301")).toBe(true);
    expect(read.has("row 150")).toBe(false);
  });

  it("holds the row being read where the person has it when rows land above", async () => {
    render(items);
    await scrollTo(ARMED_AT);
    await scrollTo(READ_AT);
    const before = present(tops().get("row 11"), "the entry for \"row 11\"") - list().scrollTop;
    render(["new 0", "new 1", ...items]);
    await act(async () => {});
    // Where the PERSON had it — not where it stood at the last arming.
    expect(present(tops().get("row 11"), "the entry for \"row 11\"") - list().scrollTop).toBe(before);
  });

  /** A scroll its event has not told of yet: WebKit scrolls off the main
   * thread, and a render can land in between. */
  const scrollUnheard = (top: number) => void (list().scrollTop = top);

  it("never throws a running scroll back when the rows come again unchanged ahead of its event", async () => {
    render(items);
    await scrollTo(READ_AT);
    scrollUnheard(READ_AT + 70);
    render([...items]);
    expect(list().scrollTop).toBe(READ_AT + 70);
    // Told of it after all, it stands.
    await scrollTo(READ_AT + 70);
    render([...items]);
    expect(list().scrollTop).toBe(READ_AT + 70);
  });

  it("carries a running scroll along with rows landing above ahead of its event", async () => {
    render(items);
    await scrollTo(READ_AT);
    const before = present(tops().get("row 11"), "the entry for \"row 11\"");
    scrollUnheard(READ_AT + 30);
    render(["new 0", "new 1", ...items]);
    await act(async () => {});
    const after = present(tops().get("row 11"), "the entry for \"row 11\"");
    expect(after).toBeGreaterThan(before);
    expect(list().scrollTop).toBe(READ_AT + 30 + (after - before));
  });

  it("leaves the scroll alone when a page lands BELOW while the person is at the end", async () => {
    // Within a row of the end the first fully visible row starts past the
    // furthest the list can scroll: the library's aligned offset for it is
    // clamped to that maximum. Held from the clamped value, the anchor is
    // off by the clamp, and a page landing below (the reach-end paging)
    // pushed the scroll forward by it — a jolt that kills a trackpad's run.
    // A viewport off the rows' grid, as real heights are: the furthest
    // scroll (total − 210) falls mid-row.
    // Estimated true, so the end is where it will measure.
    restore();
    restore = pinListViewport("list", 210, 300, MEASURED);
    const renderTrue = (list: readonly string[]) =>
      act(() =>
        root.render(
          createElement(VirtualList<string>, {
            items: list,
            itemKey: (item) => item,
            estimate: MEASURED,
            render: (item) => createElement("span", { className: "row" }, item),
            className: "list",
          }),
        ),
      );
    renderTrue(items);
    const nearEnd = items.length * MEASURED - 210 - 5;
    await scrollTo(nearEnd - 3);
    await scrollTo(nearEnd);
    renderTrue([...items, ...Array.from({ length: 10 }, (_, i) => `more ${i}`)]);
    await act(async () => {});
    expect(list().scrollTop).toBe(nearEnd);
  });

  it("finds the row being read without walking the list on every scroll", async () => {
    // A scroll event re-reads the held row's offset; with tens of thousands
    // of rows (an opened node_modules) a scan per event is the cost, so the
    // row's last place is checked first.
    const keyOf = vi.fn((item: string) => item);
    act(() =>
      root.render(
        createElement(VirtualList<string>, {
          items,
          itemKey: keyOf,
          estimate: ESTIMATE,
          render: (item) => createElement("span", { className: "row" }, item),
          className: "list",
        }),
      ),
    );
    await scrollTo(ARMED_AT);
    await scrollTo(ARMED_AT + 3);
    keyOf.mockClear();
    await scrollTo(READ_AT);
    expect(keyOf.mock.calls.length).toBeLessThan(5);
  });

  it("holds the row being read after the one it held before was removed", async () => {
    // The held row leaves (a task moved to another column) while the scroll
    // and the window's end stand still — the row under it moves up into
    // its place. Rows landing above afterwards must not push THAT row away.
    render(items);
    await act(async () => {
      list().scrollTop = 10 * MEASURED;
      list().dispatchEvent(new Event("scroll"));
    });
    const withoutHeld = items.filter((item) => item !== "row 10");
    render(withoutHeld);
    await act(async () => {});
    expect(list().scrollTop).toBe(10 * MEASURED);
    const anchor = present(tops().get("row 11"), "the entry for \"row 11\"") - list().scrollTop;

    render(["new 0", "new 1", ...withoutHeld]);
    await act(async () => {});

    expect(present(tops().get("row 11"), "the entry for \"row 11\"") - list().scrollTop).toBe(anchor);
  });

  it("stays with the rows that stayed when the one it held is moved, up or down the list, and holds them on", async () => {
    // The first row in view goes to another group, by an agent or a drag.
    for (const to of [2, 60]) {
      act(() => root.unmount());
      root = createRoot(host);
      render(items);
      await scrollTo(20 * MEASURED);
      await scrollTo(20 * MEASURED + 3);
      const view = () => ["row 22", "row 25"].map((key) => present(tops().get(key), key) - list().scrollTop);
      const stood = view();
      const moved = items.filter((item) => item !== "row 21");
      moved.splice(to, 0, "row 21");
      render(moved);
      await act(async () => {});
      expect(view(), `to ${to}`).toEqual(stood);
      render(["new 0", "new 1", ...moved]);
      await act(async () => {});
      expect(view(), `to ${to}, then rows above`).toEqual(stood);
    }
  });
});

describe("VirtualList as a grouped list", () => {
  // Groups of ten rows under a heading; every item 20 tall, a 200 window.
  const H = 20;
  type G = { key: string; head: boolean; group: number };
  const grouped = (groups: number, folded: ReadonlySet<number> = new Set()): G[] =>
    Array.from({ length: groups }, (_, g) => [
      { key: `head:${g}`, head: true, group: g },
      ...(folded.has(g) ? [] : Array.from({ length: 10 }, (_, r) => ({ key: `g${g}r${r}`, head: false, group: g }))),
    ]).flat();
  let root: Root;
  let host: HTMLElement;
  let restore: () => void = () => {};

  beforeEach(() => {
    installResizeObserver();
    document.body.innerHTML = "<div id='host'></div>";
    host = present(document.getElementById("host"), "the #host element");
    root = createRoot(host);
    restore = pinListViewport("list", 200, 300, H);
  });

  afterEach(() => {
    act(() => root.unmount());
    restore();
  });

  const render = (list: readonly G[], easeKey?: unknown, revealKey: string | null = null) =>
    act(() =>
      root.render(
        createElement(VirtualList<G>, {
          items: list,
          easeKey,
          revealKey,
          itemKey: (g) => g.key,
          estimate: H,
          render: (g) => createElement("span", { className: g.head ? "head" : "row" }, g.key),
          className: "list",
          sticky: [{
            className: "pinned",
            height: H,
            render: (first) => {
              for (let i = first; i >= 0; i--) if (list[i]?.head) return `group ${list[i].group}`;
              return null;
            },
            heads: (g) => g.head,
          }],
        }),
      ),
    );
  const list = () => present(host.querySelector<HTMLElement>(".list"), "the .list element");
  const pinned = () => host.querySelector(".pinned")?.textContent ?? null;
  const top = (key: string) => {
    const item = present([...host.querySelectorAll<HTMLElement>(".list > div:not(:first-child) > div")].find(
      (el) => el.textContent === key,
    ), "the matching item");
    return Number(present(/translateY\((-?[\d.]+)px\)/.exec(item.style.transform), "the regex match")[1]) - list().scrollTop;
  };
  const scrollTo = async (px: number) => {
    await act(async () => {
      list().scrollTop = px;
      list().dispatchEvent(new Event("scroll"));
    });
  };

  it("pins the heading of the first row in view, and moves on at a group's boundary", async () => {
    render(grouped(30));
    expect(pinned()).toBe("group 0");
    // Group 2 starts at item 22 (two groups of eleven before it).
    await scrollTo(22 * H + 5);
    expect(pinned()).toBe("group 2");
    await scrollTo(22 * H - 5);
    expect(pinned()).toBe("group 1");
  });

  it("lets the next heading push the pinned one up, by the part it has run into", async () => {
    render(grouped(30));
    const shift = () => present(host.querySelector<HTMLElement>(".pinned"), "the .pinned element").style.transform;
    // Group 2's heading starts at 22·H; the pinned heading is H tall.
    await scrollTo(22 * H - 2 * H);
    expect(pinned()).toBe("group 1");
    expect(shift()).toBe("");
    // A pixel at a time through the push, every step between renders of
    // the window: the pinned heading follows the scroll, not the renders.
    for (let into = 1; into < H; into++) {
      await scrollTo(22 * H - H + into);
      expect(pinned()).toBe("group 1");
      expect(shift()).toBe(`translateY(${-into}px)`);
    }
    // Past the top: group 2's own heading is pinned, unpushed.
    await scrollTo(22 * H + 1);
    expect(pinned()).toBe("group 2");
    expect(shift()).toBe("");
  });

  it("keeps the row being read where it is when a group above it folds", async () => {
    render(grouped(30));
    await scrollTo(100 * H);
    await scrollTo(100 * H + 3);
    const before = top("g9r1");
    // Group 1, far above the window, folds to its heading.
    render(grouped(30, new Set([1])));
    await act(async () => {});
    expect(top("g9r1")).toBe(before);
  });

  it("keeps it there when the group unfolds again", async () => {
    render(grouped(30, new Set([1])));
    await scrollTo(90 * H);
    await scrollTo(90 * H + 3);
    const before = top("g9r1");
    render(grouped(30));
    await act(async () => {});
    expect(top("g9r1")).toBe(before);
  });

  it("keeps it there when a row moves from below it to a group above it", async () => {
    const base = grouped(30);
    render(base);
    await scrollTo(100 * H);
    await scrollTo(100 * H + 3);
    const before = top("g9r1");
    // g20r0 changes status: it leaves group 20 and joins group 0.
    const moved = base.filter((g) => g.key !== "g20r0");
    moved.splice(1, 0, { key: "g20r0", head: false, group: 0 });
    render(moved);
    await act(async () => {});
    expect(top("g9r1")).toBe(before);
  });

  it("holds the place when the heading it rests on is the one that folds", async () => {
    // The first row in view is group 9's heading; group 9 folds — its
    // heading stays in the list, so the place does not move.
    render(grouped(30));
    await scrollTo(99 * H);
    await scrollTo(99 * H + 1);
    const before = top("head:9");
    render(grouped(30, new Set([9])));
    await act(async () => {});
    expect(top("head:9")).toBe(before);
  });

  describe("the person's fold, played out by the list (useFoldMotion)", () => {
    const shut = new Set([9]);
    const box = () => host.querySelector<HTMLElement>(".list > div:not(:first-child) > div[style*='overflow: clip']");
    onFakeFrames();

    it("unrolls an opened group from under its heading — even with the next heading far off screen — and ends final", async () => {
      // Read near the top: group 9 is far below, its next heading further.
      render(grouped(30, shut), shut);
      await scrollTo(95 * H);
      const open = new Set<number>();
      render(grouped(30), open);
      // A box under the heading, at nothing yet: what is below has not moved.
      expect(box()).not.toBeNull();
      expect(present(box(), "the list box").style.height).toBe("0px");
      await frames(80);
      const mid = Number.parseFloat(present(box(), "the list box").style.height);
      expect(mid).toBeGreaterThan(0);
      expect(mid).toBeLessThan(10 * H);
      await frames(200);
      // Done: no box, the layout final — the group's rows in their places.
      expect(box()).toBeNull();
      expect(top("g9r0") + list().scrollTop).toBe(100 * H);
    });

    it("keeps the element of a row that stays, and so the focus on it, as a group opens and as it shuts", async () => {
      const open = new Set<number>();
      render(grouped(30, shut), shut);
      await scrollTo(95 * H);
      const itemOf = (key: string) => [...host.querySelectorAll<HTMLElement>("[data-index]")].find((el) => el.textContent === key);
      const head = present(itemOf("head:9"), "the heading folded");
      head.tabIndex = 0;
      head.focus();
      for (const [list, token] of [[grouped(30), open], [grouped(30, shut), shut]] as const) {
        render(list, token);
        expect(box()).not.toBeNull();
        expect([itemOf("head:9") === head, document.activeElement === head]).toEqual([true, true]);
        await frames(300);
        expect(box()).toBeNull();
        expect([itemOf("head:9") === head, document.activeElement === head]).toEqual([true, true]);
      }
    });

    it("rolls a shut group up into its heading, its rows drawn as ghosts until it is done", async () => {
      const open = new Set<number>();
      render(grouped(30), open);
      await scrollTo(95 * H);
      render(grouped(30, shut), shut);
      const ghosts = () => [...host.querySelectorAll<HTMLElement>("[aria-hidden='true'][inert]")].map((g) => g.textContent);
      expect(ghosts()).toContain("g9r0");
      await frames(80);
      expect(Number.parseFloat(present(box(), "the list box").style.height)).toBeLessThan(10 * H);
      await frames(200);
      expect(box()).toBeNull();
      expect(ghosts()).toEqual([]);
    });

    it("walks the scroll the hold asks for over the fold — and lets the person's own scroll win", async () => {
      // Group 9's heading scrolled up past the top: opening brings it down.
      render(grouped(30, shut), shut);
      await scrollTo(99 * H + 15);
      render(grouped(30), new Set<number>());
      await frames(48);
      const walking = list().scrollTop;
      expect(walking).toBeLessThan(99 * H + 15);
      expect(walking).toBeGreaterThan(99 * H);
      // The person scrolls (a scrollbar drag, keys): a scroll the clock did
      // not write — the walk is theirs no more.
      await act(async () => {
        list().scrollTop = 50 * H;
        list().dispatchEvent(new Event("scroll"));
      });
      await frames(200);
      expect(list().scrollTop).toBe(50 * H);
    });

    it("moves the walk with a compensation for someone else's rows landing above — the heading still ends at the top", async () => {
      render(grouped(30, shut), shut);
      await scrollTo(99 * H + 15);
      const open = new Set<number>();
      const opened = grouped(30);
      render(opened, open);
      await frames(48);
      // An agent puts five tasks at the top of group 0, far above.
      const landed = [opened[0], ...Array.from({ length: 5 }, (_, i) => ({ key: `new${i}`, head: false, group: 0 })), ...opened.slice(1)];
      render(landed, open);
      await frames(200);
      expect(top("head:9")).toBe(0);
      expect(list().scrollTop).toBe(104 * H);
    });

    it("keeps no more rows spare for its walk, however far it goes", async () => {
      const group = (g: number, folded = false): G[] => [
        { key: `head:${g}`, head: true, group: g },
        ...(folded ? [] : Array.from({ length: 500 }, (_, r) => ({ key: `g${g}r${r}`, head: false, group: g }))),
      ];
      const open = new Set<number>();
      render([...group(0), ...group(1)], open);
      await scrollTo(400 * H);
      render([...group(0, true), ...group(1)], new Set([0]));
      await frames(FOLD_MOTION_MS + 32);
      // Landed, and the scroll it wrote not yet taken for over.
      expect(box()).toBeNull();
      expect(list().scrollTop).toBe(0);
      expect(host.querySelectorAll("[data-index]").length).toBeLessThanOrEqual(10 + 7);
    });

    it("lets go of the walk the moment the person reaches for the wheel, before the scroll even moves", async () => {
      render(grouped(30, shut), shut);
      await scrollTo(99 * H + 15);
      render(grouped(30), new Set<number>());
      await frames(48);
      const held = list().scrollTop;
      await act(async () => {
        list().dispatchEvent(new Event("wheel"));
      });
      await frames(200);
      expect(list().scrollTop).toBe(held);
    });

    it("pins the heading of the group shutting while its ghosts still fill the top", async () => {
      // Reading deep in group 9 (its rows from 100·H), then shutting it.
      const open = new Set<number>();
      render(grouped(30), open);
      await scrollTo(100 * H + 3 * H);
      expect(pinned()).toBe("group 9");
      render(grouped(30, shut), shut);
      await frames(16);
      expect(pinned()).toBe("group 9");
    });

    it("lands the fold before a reveal moves the scroll", async () => {
      render(grouped(30, shut), shut);
      await scrollTo(95 * H);
      render(grouped(30), new Set<number>());
      expect(box()).not.toBeNull();
      render(grouped(30), new Set<number>(), "g20r5");
      expect(box()).toBeNull();
    });

    it("keeps unrolling through an agent's change — a row moved elsewhere lands still, the fold goes on", async () => {
      render(grouped(30, shut), shut);
      await scrollTo(95 * H);
      const open = new Set<number>();
      const opened = grouped(30);
      render(opened, open);
      await frames(48);
      const moved = opened.filter((g) => g.key !== "g20r0");
      moved.splice(1, 0, { key: "g20r0", head: false, group: 0 });
      render(moved, open);
      expect(box()).not.toBeNull();
      await frames(200);
      expect(box()).toBeNull();
      expect(top("g9r0") + list().scrollTop).toBe(101 * H);
    });

    it("turns a group folded back mid-way round from where it has got to — no snap shut first", async () => {
      render(grouped(30, shut), shut);
      await scrollTo(95 * H);
      render(grouped(30), new Set<number>());
      await frames(48);
      const opened = Number.parseFloat(present(box(), "the list box").style.height);
      expect(opened).toBeGreaterThan(0);
      // Shut again before it is open: the box goes on from that height.
      render(grouped(30, shut), new Set(shut));
      expect(Number.parseFloat(present(box(), "the list box").style.height)).toBeCloseTo(opened);
      await frames(300);
      expect(box()).toBeNull();
    });

    it("lets a fold elsewhere play on while the next one starts", async () => {
      render(grouped(30, new Set([9, 10])), new Set([9, 10]));
      await scrollTo(95 * H);
      render(grouped(30, new Set([10])), new Set([10]));
      await frames(48);
      render(grouped(30), new Set<number>());
      // Two boxes: group 9 still unrolling, group 10 just begun.
      expect(host.querySelectorAll(".list > div:not(:first-child) > div[style*='overflow: clip']").length).toBe(2);
      await frames(300);
      expect(box()).toBeNull();
    });

    it("lands a fold in flight the moment reduced motion is asked for", async () => {
      const answers: FakeMediaQueryList[] = [];
      const original = window.matchMedia;
      window.matchMedia = (query) => {
        const answer = new FakeMediaQueryList(query, false);
        answers.push(answer);
        return answer;
      };
      try {
        render(grouped(30, shut), shut);
        await scrollTo(95 * H);
        render(grouped(30), new Set<number>());
        await frames(16);
        expect(box()).not.toBeNull();
        await act(async () => {
          for (const answer of answers) answer.change(true);
        });
        expect(box()).toBeNull();
      } finally {
        window.matchMedia = original;
      }
    });

    it("clips its boxes without making them scroll containers, so the wheel stays the list's", async () => {
      render(grouped(30, shut), shut);
      await scrollTo(95 * H);
      render(grouped(30), new Set<number>());
      expect(present(box(), "the list box").style.overflow).toBe("clip");
    });

    it("lands at once under reduced motion", async () => {
      const original = window.matchMedia;
      window.matchMedia = (query) => new FakeMediaQueryList(query, query.includes("reduce"));
      try {
        render(grouped(30, shut), shut);
        await scrollTo(95 * H);
        render(grouped(30), new Set<number>());
        expect(box()).toBeNull();
      } finally {
        window.matchMedia = original;
      }
    });
  });

  describe("the person's own fold (easeKey) holds the heading folded", () => {
    // Group 9 folded: its heading is item 99, at 99·H.
    const shut = new Set([9]);
    // Each case reads where the fold ENDS: it plays it out before reading.
    onFakeFrames();

    it("opens a group whose heading is scrolled up under the top edge BELOW it — the heading comes down to the top", async () => {
      render(grouped(30, shut), shut);
      await scrollTo(99 * H);
      await scrollTo(99 * H + 5);
      const open = new Set<number>();
      render(grouped(30), open);
      await playedOut();
      expect(top("head:9")).toBe(0);
      expect(top("g9r0")).toBe(H);
    });

    it("leaves the scroll alone when the heading opened is in view — the rows push down what is under it", async () => {
      render(grouped(30, shut), shut);
      await scrollTo(97 * H);
      await scrollTo(97 * H + 2);
      const before = top("head:9");
      const open = new Set<number>();
      render(grouped(30), open);
      await playedOut();
      expect(top("head:9")).toBe(before);
      expect(top("g9r0")).toBe(before + H);
    });

    it("shuts a group read deep inside onto its heading, at the top", async () => {
      const open = new Set<number>();
      render(grouped(30), open);
      await scrollTo(99 * H + 5 * H);
      await scrollTo(99 * H + 5 * H + 3);
      render(grouped(30, shut), shut);
      await playedOut();
      expect(top("head:9")).toBe(0);
      expect(top("head:10")).toBe(H);
    });

    it("holds nothing on a later change that was not the person's — the row being read stays", async () => {
      render(grouped(30, shut), shut);
      await scrollTo(99 * H + 5);
      const open = new Set<number>();
      render(grouped(30), open);
      await playedOut();
      await scrollTo(150 * H);
      await scrollTo(150 * H + 3);
      const before = top("g13r7");
      // The same rows again (a tick re-dated them), under the same token.
      render(grouped(30), open);
      await playedOut();
      expect(top("g13r7")).toBe(before);
      // An agent's move above, under the same token.
      const moved = grouped(30).filter((g) => g.key !== "g20r0");
      moved.splice(1, 0, { key: "g20r0", head: false, group: 0 });
      render(moved, open);
      await playedOut();
      expect(top("g13r7")).toBe(before);
    });
  });
});

describe("VirtualList with headings of two levels", () => {
  // Every item 20 tall, a 200 window. Each group: a loose row, then two
  // works of twenty rows.
  const H = 20;
  const items = Array.from({ length: 6 }, (_, g) => [
    `group ${g}`,
    `loose ${g}`,
    ...["a", "b"].flatMap((w) => [`work ${g}${w}`, ...Array.from({ length: 20 }, (_, r) => `row ${g}${w}${r}`)]),
  ]).flat();
  const isGroup = (item: string) => item.startsWith("group");
  const isWork = (item: string) => item.startsWith("work");
  /** Where the item starts, in pixels. */
  const at = (item: string) => items.indexOf(item) * H;
  let root: Root;
  let host: HTMLElement;
  let restore: () => void = () => {};

  beforeEach(() => {
    installResizeObserver();
    document.body.innerHTML = "<div id='host'></div>";
    host = present(document.getElementById("host"), "the #host element");
    root = createRoot(host);
    restore = pinListViewport("list", 200, 300, H);
  });
  afterEach(() => {
    act(() => root.unmount());
    restore();
  });

  const render = (revealKey: string | null = null, goTo: ListPlace | null = null, goToKeeps = false) =>
    act(() =>
      root.render(
        createElement(VirtualList<string>, {
          items,
          revealKey,
          goTo,
          goToKeeps,
          itemKey: (item) => item,
          estimate: H,
          render: (item) => createElement("span", null, item),
          className: "list",
          sticky: [
            { className: "outer", height: H, heads: isGroup, render: (first) => headingAt(items, first, isGroup) },
            {
              className: "inner",
              heads: isWork,
              render: (first) => {
                const heading = headingAt(items, first, (item) => isGroup(item) || isWork(item));
                return heading !== null && isWork(heading) ? heading : null;
              },
            },
          ],
        }),
      ),
    );
  const list = () => present(host.querySelector<HTMLElement>(".list"), "the .list element");
  const layer = (name: string) => present(host.querySelector<HTMLElement>(`.${name}`), name);
  const pinned = () => [layer("outer").textContent, layer("inner").textContent];
  const scrollTo = async (px: number) => {
    await act(async () => {
      list().scrollTop = px;
      list().dispatchEvent(new Event("scroll"));
    });
  };

  it("pins each level's heading, the inner by the row right under the outer one", async () => {
    render();
    expect(pinned()).toEqual(["group 0", ""]);
    await scrollTo(at("work 1a") - H - 1);
    expect(pinned()).toEqual(["group 1", ""]);
    await scrollTo(at("work 1a") - H + 1);
    expect(pinned()).toEqual(["group 1", "work 1a"]);
    await scrollTo(at("work 1b") + 3 * H);
    expect(pinned()).toEqual(["group 1", "work 1b"]);
  });

  it("lets the next work push the inner heading out, and the next group too, from under the outer one", async () => {
    render();
    for (const next of ["work 1b", "group 2"]) {
      // It reaches the inner heading's foot, two headings down.
      await scrollTo(at(next) - 2 * H);
      expect([layer("inner").style.transform, layer("outer").style.transform]).toEqual(["", ""]);
      await scrollTo(at(next) - 2 * H + 7);
      expect([layer("inner").style.transform, layer("outer").style.transform]).toEqual(["translateY(-7px)", ""]);
    }
    expect(Number(layer("outer").style.zIndex)).toBeGreaterThan(Number(layer("inner").style.zIndex));
    // Then the group's heading pushes the outer one, with none under it.
    await scrollTo(at("group 2") - H + 7);
    expect(pinned()).toEqual(["group 1", ""]);
    expect(layer("outer").style.transform).toBe("translateY(-7px)");
  });

  it("keeps what Tab brings into view from under the headings, one of them out of view for now too", async () => {
    render();
    const room = () => list().style.scrollPaddingTop;
    // With nothing in it the layer has no height.
    Object.defineProperty(layer("inner"), "offsetHeight", { get: () => (layer("inner").textContent ? H + 10 : 0) });
    await scrollTo(at("row 1a4"));
    expect([pinned(), room()]).toEqual([["group 1", "work 1a"], `${2 * H + 10}px`]);
    await scrollTo(at("group 2"));
    expect([pinned(), room()]).toEqual([["group 2", ""], `${2 * H + 10}px`]);
  });

  it("reveals a row below a heading that turns out taller than its guess, and is not pulled back there later", async () => {
    render();
    await scrollTo(at("row 3b5"));
    const tall = 2 * H + 8;
    Object.defineProperty(layer("inner"), "offsetHeight", { get: () => (layer("inner").textContent === "work 2a" ? tall : H) });
    const under = at("row 2a14") - H - tall;
    render("row 2a14");
    await scrollTo(list().scrollTop);
    expect([pinned(), list().scrollTop]).toEqual([["group 2", "work 2a"], under]);
    // The person goes on from there, then where the row is under it again.
    await scrollTo(under + 100);
    await scrollTo(under + 10);
    expect(list().scrollTop).toBe(under + 10);

    // One brought in at the foot is no such row, whatever heads the view.
    await scrollTo(0);
    render("row 2a4");
    const foot = at("row 2a4") + H - 200;
    await scrollTo(list().scrollTop);
    expect(list().scrollTop).toBe(foot);
    await scrollTo(at("row 2a4") - H - 5);
    expect([pinned()[1], list().scrollTop]).toEqual(["work 2a", at("row 2a4") - H - 5]);
  });

  it("lets go of a revealed row once taken to a place: scrolled on there, the list is not pulled to it", async () => {
    render();
    await scrollTo(at("row 3b5"));
    const place = { key: "row 1b3", by: 0, group: "group 1", top: at("row 1b3") };
    render("row 2a14", place);
    await scrollTo(list().scrollTop);
    expect(list().scrollTop).toBe(place.top);
    await scrollTo(at("row 2a2"));
    expect([pinned()[1], list().scrollTop]).toEqual(["work 2a", at("row 2a2")]);
  });

  it("on the way back to a place shows the row it keeps below the headings over it, which it stood under there", async () => {
    render();
    const place = (row: string, by: number): ListPlace => ({ key: row, by, group: "group 2", top: at(row) + by, shown: H });
    // Whole in the box, and half of it under the work's heading.
    render("row 2a4", place("row 2a2", H / 2), true);
    await scrollTo(list().scrollTop);
    expect([pinned(), list().scrollTop]).toEqual([["group 2", "work 2a"], at("row 2a4") - 2 * H]);
    // Right under them it shows whole.
    render("row 2a4", place("row 2a2", 0), true);
    expect(list().scrollTop).toBe(at("row 2a2"));
  });

  it("reveals a row upward to below the headings over it: both, or the outer one alone", async () => {
    render();
    await scrollTo(at("row 3b5"));
    render("row 2a4");
    expect(list().scrollTop).toBe(at("row 2a4") - 2 * H);
    render("loose 1");
    expect(list().scrollTop).toBe(at("loose 1") - H);
  });
});
