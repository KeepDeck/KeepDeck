// @vitest-environment happy-dom
import { act, createRef } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { installTokenWorker } from "@keepdeck/code-kit/testing";
import { CodeView } from "./CodeView";
import { installResizeObserver, pinListViewport } from "./virtualGeometry.test-support";
import { glyphRects } from "./codeGeometry.test-support";

describe("CodeView", () => {
  let panel: HTMLDivElement;
  let root: Root;
  let restore: () => void;

  beforeEach(() => {
    installResizeObserver();
    restore = pinListViewport("panel", 400, 800, 20);
    panel = document.body.appendChild(document.createElement("div"));
    panel.className = "panel";
    root = createRoot(panel);
  });

  afterEach(() => {
    act(() => root.unmount());
    panel.remove();
    restore();
  });

  function show(text: string, wrap = false, lang: string | null = null) {
    return act(async () => {
      root.render(<CodeView text={text} scrollRef={{ current: panel }} lang={lang} wrap={wrap} />);
    });
  }

  function scroll(top: number) {
    act(() => {
      panel.scrollTop = top;
      panel.dispatchEvent(new Event("scroll"));
    });
  }

  it("mounts plain text even when the parent scroll ref attaches in the same commit", async () => {
    const scrollRef = createRef<HTMLDivElement>();
    await act(async () => root.render(
      <div className="panel" ref={scrollRef}>
        <CodeView scrollRef={scrollRef} text="plain" lang={null} wrap={false} />
      </div>,
    ));
    expect(panel.querySelector(".kd-code__text")?.textContent).toBe("plain");
  });

  function key(key: string, options: KeyboardEventInit = {}, target: HTMLElement = panel) {
    act(() => {
      target.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...options }));
    });
  }

  function copy() {
    const clipboardData = new DataTransfer();
    const event = new ClipboardEvent("copy", { bubbles: true, cancelable: true, clipboardData });
    panel.dispatchEvent(event);
    return clipboardData.getData("text/plain");
  }

  it("copies ranges beyond the window and selects whole graphemes from the keyboard", async () => {
    const text = "😀\tA\r\n" + "more\r\n".repeat(200) + "finish";
    await show(text);
    key("ArrowRight", { shiftKey: true });
    expect(copy()).toBe("😀");
    key("PageDown", { shiftKey: true });
    key("PageDown", { shiftKey: true });
    expect(copy()).toBe(text.slice(0, text.indexOf("more") + 37 * 6 + 2));
    key("a", { metaKey: true });
    scroll(2000);
    expect(copy()).toBe(text);
    expect(panel.querySelector('[data-index="0"]')).toBeNull();
    expect(panel.querySelector("mark")?.textContent).toBe("more");
  });

  it("paints distinct RTL offsets and keeps the nearest visual edge across lines", async () => {
    await show("אבגד\nאבגד");
    const rects = glyphRects((_, col) => new DOMRect(30 - col * 10, 0, 10, 20));
    const x = () => panel.querySelector<HTMLElement>("[data-caret]")?.style.getPropertyValue("--kd-caret-x");
    try {
      key("ArrowRight");
      key("Home");
      expect(x()).toBe("40px");
      key("ArrowDown", { shiftKey: true });
      expect(copy()).toBe("אבגד\n");
      key("ArrowUp", { shiftKey: true });
      expect(copy()).toBe("");
      expect(x()).toBe("40px");
      key("ArrowRight");
      key("ArrowRight");
      expect(x()).toBe("20px");
      key("ArrowDown", { shiftKey: true });
      expect(copy()).toBe("גד\nאב");
      expect(x()).toBe("20px");
      key("End");
      expect(x()).toBe("0px");
    } finally {
      rects.mockRestore();
    }
  });

  it("hits either edge of a reversed run in LTR code", async () => {
    await show("AאבB");
    const cell = panel.querySelector<HTMLElement>('[data-line="0"]');
    if (!cell) throw new Error("Missing first line");
    const rects = glyphRects((_, col) => new DOMRect([0, 20, 10, 30][col], 0, 10, 20));
    const click = (clientX: number) => act(() => {
      cell.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, clientX, clientY: 9 }));
      window.dispatchEvent(new MouseEvent("mouseup"));
    });
    try {
      click(29);
      expect(cell.style.getPropertyValue("--kd-caret-x")).toBe("30px");
      key("End", { shiftKey: true });
      expect(copy()).toBe("אבB");
      click(11);
      expect(cell.style.getPropertyValue("--kd-caret-x")).toBe("10px");
      key("End", { shiftKey: true });
      expect(copy()).toBe("B");
    } finally {
      rects.mockRestore();
    }
  });

  it.each([
    { clientX: 9, down: "אבB\nA", suffix: "אבB" },
    { clientX: 11, down: "B\nAאב", suffix: "B" },
    { clientX: 29, down: "אבB\nA", suffix: "אבB" },
    { clientX: 31, down: "B\nAאב", suffix: "B" },
  ])("returns to the same logical edge at a bidi boundary from x=$clientX", async ({ clientX, down, suffix }) => {
    await show("AאבB\nAאבB");
    const cell = panel.querySelector<HTMLElement>('[data-line="0"]');
    if (!cell) throw new Error("Missing first line");
    const rects = glyphRects((_, col) => new DOMRect([0, 20, 10, 30][col], 0, 10, 20));
    try {
      act(() => {
        cell.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, clientX, clientY: 9 }));
        window.dispatchEvent(new MouseEvent("mouseup"));
      });
      key("ArrowDown", { shiftKey: true });
      expect(copy()).toBe(down);
      key("ArrowUp", { shiftKey: true });
      expect(copy()).toBe("");
      key("End", { shiftKey: true });
      expect(copy()).toBe(suffix);
    } finally {
      rects.mockRestore();
    }
  });

  it.each([
    { clientX: 299, edge: 6.7998046875, offset: 1, wrap: false },
    { clientX: 313, edge: 20, offset: 1, wrap: false },
    { clientX: 301, edge: 6, offset: 3, wrap: false },
    { clientX: 316, edge: 20.001953125, offset: 3, wrap: false },
    { clientX: 301, edge: 6, offset: 3, wrap: true },
  ])("uses the visible WebKit fragment at x=$clientX across bidi rows (soft wrap $wrap)", async ({
    clientX, edge, offset, wrap,
  }) => {
    const row = "AאבB";
    const text = row + (wrap ? "" : "\n") + row;
    await show(text, true);
    const cells = [...panel.querySelectorAll<HTMLElement>("[data-line]")];
    cells.forEach((cell, index) => {
      cell.getBoundingClientRect = () => new DOMRect(294, 12 + index * 20, 576, wrap ? 40 : 20);
    });
    // Positive fragments measured in WKWebView at 2x. A and ב overlap.
    // Model an extra zero-width fragment on the far side of the RTL run.
    const fragments = new Map<DOMRect, DOMRect[]>();
    const rects = glyphRects((line, col) => {
      const band = line + Math.floor(col / row.length);
      const top = 15 + band * 20;
      const i = col % row.length;
      const left = [294, 307, 300, 314.001953125][i];
      const width = [6.7998046875, 7, 8, 6.7998046875][i];
      // An inline mark can move the original edge during the return trip.
      const shift = !band && i === 2 && cells[0].querySelector("mark") ? 1 : 0;
      const part = new DOMRect(left + shift, top, width, 13);
      if (i !== 1 && i !== 3) return part;
      const union = new DOMRect(300, top, part.right - 300, 13);
      fragments.set(union, [new DOMRect(300, top, 0, 13), part]);
      return union;
    });
    const pieces = vi.spyOn(Range.prototype, "getClientRects").mockImplementation(function (this: Range) {
      const rect = this.getBoundingClientRect();
      const parts = fragments.get(rect) ?? [rect];
      return Object.assign(parts, { item: (i: number) => parts[i] ?? null });
    });
    try {
      act(() => {
        cells[0].dispatchEvent(new MouseEvent("mousedown", { bubbles: true, clientX, clientY: 22 }));
        window.dispatchEvent(new MouseEvent("mouseup"));
      });
      const x = () => parseFloat(cells[0].style.getPropertyValue("--kd-caret-x"));
      expect(x()).toBeCloseTo(edge, 5);
      key("ArrowDown", { shiftKey: true });
      expect(copy()).toBe(text.slice(offset, text.length - row.length + offset));
      key("ArrowUp", { shiftKey: true });
      expect(copy()).toBe("");
      expect(x()).toBeCloseTo(edge, 5);
      key("End", { shiftKey: true });
      expect(copy()).toBe(text.slice(offset, wrap ? text.length : row.length));
    } finally {
      pieces.mockRestore();
      rects.mockRestore();
    }
  });

  it("narrows a long RTL run with range boxes before measuring individual glyphs", async () => {
    const line = "אבגד".repeat(4096);
    await show(line);
    const cell = panel.querySelector<HTMLElement>('[data-line="0"]');
    if (!cell) throw new Error("Missing first line");
    const rects = glyphRects((_, col) => new DOMRect((line.length - 1 - col) * 10, 0, 10, 20));
    let units = 0;
    const ranges = vi.spyOn(Range.prototype, "getClientRects").mockImplementation(function (this: Range) {
      if (this.endOffset - this.startOffset === 1) units++;
      const left = (line.length - this.endOffset) * 10;
      const rect = new DOMRect(left, 0, (this.endOffset - this.startOffset) * 10, 20);
      return Object.assign([rect], { item: (i: number) => i === 0 ? rect : null });
    });
    try {
      act(() => {
        cell.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, clientX: 21, clientY: 9 }));
        window.dispatchEvent(new MouseEvent("mouseup"));
      });
      expect(cell.style.getPropertyValue("--kd-caret-x")).toBe("20px");
      // A single glyph now uses getClientRects too. Keep separate budgets
      // for interval probes and individual glyph measurements.
      expect(ranges.mock.calls.length - units).toBeLessThan(32);
      expect(rects.mock.calls.length + units).toBeLessThan(40);
      key("End", { shiftKey: true });
      expect(copy()).toBe("גד");
    } finally {
      ranges.mockRestore();
      rects.mockRestore();
    }
  });

  it("distinguishes both edges of one soft break when clicking and moving down", async () => {
    await show("abcdefghijkl", true);
    const cell = panel.querySelector<HTMLElement>('[data-line="0"]');
    if (!cell) throw new Error("Missing first line");
    // WebKit reports a trailing box on row zero along with the first
    // character of row one. Their union has its centre on row zero.
    const union = new DOMRect(0, 3, 40, 33);
    const rects = glyphRects((_, col) => col === 4 ? union
      : new DOMRect(col % 4 * 10, Math.floor(col / 4) * 20 + 3, 10, 13));
    const pieces = vi.spyOn(Range.prototype, "getClientRects").mockImplementation(function (this: Range) {
      const rect = this.getBoundingClientRect();
      const parts = rect === union ? [new DOMRect(40, 3, 0, 13), new DOMRect(0, 23, 10, 13)] : [rect];
      return Object.assign(parts, { item: (i: number) => parts[i] ?? null });
    });
    const click = (clientX: number, clientY: number) => act(() => {
      cell.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, clientX, clientY }));
      window.dispatchEvent(new MouseEvent("mouseup"));
    });
    const point = () => ["x", "y"].map(axis => cell.style.getPropertyValue("--kd-caret-" + axis));
    try {
      click(39, 9);
      expect(point()).toEqual(["40px", "0px"]);
      key("ArrowDown", { shiftKey: true });
      expect(point()).toEqual(["40px", "20px"]);
      expect(copy()).toBe("efgh");
      click(1, 29);
      expect(point()).toEqual(["0px", "20px"]);
      key("ArrowDown", { shiftKey: true });
      expect(point()).toEqual(["0px", "40px"]);
      expect(copy()).toBe("efgh");
    } finally {
      pieces.mockRestore();
      rects.mockRestore();
    }
  });

  it("anchors Shift+Down at the result of a pending Down after the origin remounts", async () => {
    await show("abcdefghijkl\n" + "next\n".repeat(500), true);
    const rects = glyphRects((_, col) => new DOMRect(col % 4 * 10, Math.floor(col / 4) * 20, 10, 20));
    try {
      key("ArrowRight");
      scroll(6000);
      expect(panel.querySelector('[data-line="0"]')).toBeNull();
      key("ArrowDown");
      expect(panel.querySelector('[data-line="0"]')).toBeNull();
      key("ArrowDown", { shiftKey: true });
      scroll(panel.scrollTop);
      expect(copy()).toBe("fghi");
      key("ArrowUp", { shiftKey: true });
      expect(copy()).toBe("");
    } finally {
      rects.mockRestore();
    }
  });

  it("bounds held Shift+Down while waiting for the retired origin", async () => {
    const line = "abcd".repeat(100);
    await show(line + "\n" + "next\n".repeat(500), true);
    const rects = glyphRects((_, col) => new DOMRect(col % 4 * 10, Math.floor(col / 4) * 20, 10, 20));
    try {
      key("ArrowRight");
      scroll(6000);
      key("ArrowDown");
      for (let i = 0; i < 64; i++) key("ArrowDown", { shiftKey: true, repeat: i > 0 });
      expect(panel.querySelector('[data-line="0"]')).toBeNull();
      rects.mockClear();
      scroll(panel.scrollTop);
      // One plain movement establishes the anchor, then four queued extensions.
      expect(copy()).toBe(line.slice(5, 21));
      expect(rects.mock.calls.length).toBeLessThan(100);
    } finally {
      rects.mockRestore();
    }
  });

  it.each([false, true])("answers the next arrow after the reader scrolls away from a move in flight, Shift %s", async shiftKey => {
    const text = "abcd\n".repeat(500);
    await show(text);
    const rects = glyphRects((_, col) => new DOMRect(col * 10, 0, 10, 20));
    try {
      key("ArrowRight");
      scroll(6000);
      // More held repeats than the queue takes, and the row never mounts.
      for (let i = 0; i < 8; i++) key("ArrowDown", { shiftKey, repeat: i > 0 });
      scroll(6000);
      act(() => {
        window.dispatchEvent(new Event("blur"));
        window.dispatchEvent(new Event("focus"));
      });
      key("ArrowDown", { shiftKey });
      expect(panel.scrollTop).toBeLessThan(400);
      scroll(panel.scrollTop);
      expect(panel.querySelector<HTMLElement>("[data-caret]")?.dataset.line).toBe("1");
      expect(copy()).toBe(shiftKey ? text.slice(1, 6) : "");
      key("ArrowUp", { shiftKey });
      expect(panel.querySelector<HTMLElement>("[data-caret]")?.dataset.line).toBe("0");
    } finally {
      rects.mockRestore();
    }
  });

  it("measures a retired long origin before taking a visual page step", async () => {
    const line = "abcd".repeat(4096);
    await show(line + "\n" + "next\n".repeat(500), true);
    const rects = glyphRects((_, col) => new DOMRect(col % 4 * 10, Math.floor(col / 4) * 20, 10, 20));
    try {
      key("ArrowRight");
      scroll(6000);
      expect(panel.querySelector('[data-line="0"]')).toBeNull();
      rects.mockClear();
      key("PageDown", { shiftKey: true });
      expect(panel.scrollTop).toBe(0);
      scroll(panel.scrollTop);
      expect(copy()).toBe(line.slice(1, 77));
      expect(panel.querySelector<HTMLElement>("[data-caret]")?.dataset.line).toBe("0");
      expect(panel.querySelectorAll("[data-line]").length).toBeLessThan(100);
      expect(rects.mock.calls.length).toBeLessThan(100);
    } finally {
      rects.mockRestore();
    }
  });

  it("moves by visual pages within one tall line, then across CRLF and back", async () => {
    const line = "abcd".repeat(21);
    await show(line + "\r\nend", true);
    for (const cell of panel.querySelectorAll<HTMLElement>("[data-line]")) {
      const top = cell.dataset.line === "0" ? 0 : 420;
      cell.getBoundingClientRect = () => new DOMRect(0, top - panel.scrollTop, 40, top ? 20 : 420);
    }
    const rects = glyphRects((row, col) => new DOMRect(col % 4 * 10,
      (row ? 420 : Math.floor(col / 4) * 20) - panel.scrollTop, 10, 20));
    try {
      key("ArrowRight");
      key("PageDown", { shiftKey: true });
      expect(copy()).toBe(line.slice(1, 77));
      key("ArrowDown", { shiftKey: true });
      expect(copy()).toBe(line.slice(1, 81));
      expect(panel.scrollTop).toBe(20);
      key("ArrowDown", { shiftKey: true });
      expect(copy()).toBe(line.slice(1) + "\r\ne");
      key("ArrowUp", { shiftKey: true });
      expect(copy()).toBe(line.slice(1, 81));
      await show("replacement", true);
      expect(panel.querySelector("[data-caret]")).toBeNull();
    } finally {
      rects.mockRestore();
    }
  });

  it("keeps a mouse selection when its start scrolls out of the window", async () => {
    const text = "first\n" + "more\t\r\n".repeat(199) + "last";
    await show(text);
    const start = panel.querySelector<HTMLElement>('[data-line="0"]');
    if (!start) throw new Error("Missing first line");
    act(() => { start.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, clientX: 0 })); });
    scroll(2000);
    const end = panel.querySelector('[data-line="101"]');
    const hit = vi.spyOn(document, "elementFromPoint").mockReturnValue(end);
    try {
      act(() => {
        window.dispatchEvent(new MouseEvent("mousemove", { clientX: 799, clientY: 28 }));
        window.dispatchEvent(new MouseEvent("mouseup"));
      });
      expect(copy()).toBe("first\n" + "more\t\r\n".repeat(100) + "more\t");
    } finally {
      hit.mockRestore();
    }
  });

  it("finds a line beyond the DOM, selects the match and returns focus on Escape", async () => {
    await show("start\n" + "row\n".repeat(500) + "found it");
    panel.tabIndex = 0;
    key("f", { metaKey: true });
    const input = panel.querySelector("input");
    if (!input) throw new Error("Missing search");
    act(() => {
      const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set;
      set?.call(input, "found");
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    expect(panel.scrollTop).toBeGreaterThan(9000);
    scroll(panel.scrollTop);
    expect(panel.querySelector("mark")?.textContent).toBe("found");
    key("Escape", {}, input);
    expect(panel.querySelector("input")).toBeNull();
    expect(document.activeElement).toBe(panel);
    expect(copy()).toBe("found");
  });

  it("matches physical shortcuts on non-Latin layouts and leaves system chords alone", async () => {
    await show("abcde");
    key("а", { metaKey: true, ctrlKey: true, code: "KeyF" });
    expect(panel.querySelector("input")).toBeNull();
    key("ф", { metaKey: true, code: "KeyA" });
    expect(copy()).toBe("abcde");
    key("ArrowLeft");
    key("ArrowRight", { shiftKey: true });
    expect(copy()).toBe("a");
    key("а", { metaKey: true, code: "KeyF" });
    expect(panel.querySelector("input")).not.toBeNull();
  });

  it("scrolls horizontally to a match even far beyond the visible columns", async () => {
    await show("x".repeat(3000) + "needle");
    Object.defineProperty(panel, "clientWidth", { value: 800 });
    key("f", { metaKey: true });
    const input = panel.querySelector("input");
    if (!input) throw new Error("Missing search");
    const original = Element.prototype.getBoundingClientRect;
    Element.prototype.getBoundingClientRect = function () {
      return this.tagName === "MARK" ? new DOMRect(20000, 0, 40, 20) : original.call(this);
    };
    act(() => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(input, "needle");
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    expect(panel.scrollLeft).toBeGreaterThan(19000);
  });

  it("only mounts a viewport plus overscan and reuses the color request across 60k lines", async () => {
    const requests = installTokenWorker();
    const before = requests.length;
    const text = Array.from({ length: 60_000 }, (_, i) => String(i)).join("\r\n");
    await show(text, false, "typescript");
    expect(panel.scrollHeight).toBe(60_000 * 20);
    for (const index of [0, 29_999, 59_980, 100]) {
      scroll(index * 20);
      expect(panel.querySelectorAll(".kd-code__row").length).toBeLessThanOrEqual(61);
      const row = panel.querySelector(`[data-index="${index}"]`);
      expect(row?.querySelector(".kd-code__number")?.textContent).toBe(String(index + 1));
      expect(row?.querySelector(".kd-code__text span")?.textContent).toBe(String(index));
    }
    await show(text, true, "typescript");
    expect(requests.slice(before)).toEqual([{ text, lang: "typescript" }]);
  });

  it("drops offscreen wrapped heights and keeps the line at the top", async () => {
    const rect = Element.prototype.getBoundingClientRect;
    Element.prototype.getBoundingClientRect = function () {
      return this.matches('.kd-code--wrap [data-index="0"]')
        ? new DOMRect(0, 0, 800, 200) : rect.call(this);
    };
    const text = "wide" + "\n".repeat(199);
    await show(text, true);
    expect(panel.scrollHeight).toBe(4180);
    scroll(2180);
    expect(panel.querySelector('[data-index="0"]')).toBeNull();
    await show(text, false);
    expect(panel.scrollHeight).toBe(4000);
    expect(panel.scrollTop).toBe(2000);
    expect(panel.querySelector<HTMLElement>('[data-index="100"]')?.style.top).toBe("2000px");
  });

  it("finishes a correction clamped by the previous scroll height", async () => {
    const rect = Element.prototype.getBoundingClientRect;
    Element.prototype.getBoundingClientRect = function () {
      return this.matches('.kd-code--wrap [data-index="77"]')
        ? new DOMRect(0, 0, 800, 120) : rect.call(this);
    };
    let top = 0;
    Object.defineProperty(panel, "scrollTop", {
      get: () => top,
      set: (y: number) => { top = Math.min(y, panel.scrollHeight - panel.clientHeight); },
    });
    const text = "line\n".repeat(99);
    await show(text);
    scroll(1600);
    await show(text, true);
    expect(panel.scrollHeight).toBe(2100);
    expect(panel.scrollTop).toBe(1700);
  });

  it("positions the next line before an observer reports a tall newly mounted line", async () => {
    const rect = Element.prototype.getBoundingClientRect;
    Element.prototype.getBoundingClientRect = function () {
      return this.matches('[data-index="150"]') ? new DOMRect(0, 0, 800, 400) : rect.call(this);
    };
    globalThis.ResizeObserver = class extends ResizeObserver {
      observe(element: Element) {
        if (!element.hasAttribute("data-index")) super.observe(element);
      }
    };
    await show("line\n".repeat(300), true);
    scroll(3000);
    expect(panel.querySelector<HTMLElement>('[data-index="151"]')?.style.top).toBe("3400px");
  });

  it("holds the same logical row when a resize shortens it past the reading point", async () => {
    let width = 400;
    const rect = Element.prototype.getBoundingClientRect;
    Element.prototype.getBoundingClientRect = function () {
      return this.matches('[data-index="0"]')
        ? new DOMRect(0, 0, width, width === 400 ? 800 : 360) : rect.call(this);
    };
    Object.defineProperty(panel, "clientWidth", { get: () => width });
    const resize: (() => void)[] = [];
    globalThis.ResizeObserver = class extends ResizeObserver {
      constructor(cb: ResizeObserverCallback) {
        super(cb);
        resize.push(() => cb([], this));
      }
    };
    await show("wide" + "\n".repeat(199), true);
    scroll(550);
    width = 800;
    act(() => resize.forEach((notify) => notify()));
    expect(panel.scrollTop).toBeLessThan(360);
    expect(panel.querySelector('[data-index="0"]')).not.toBeNull();
  });

  it("keeps the width of unseen lines, but clears horizontal scroll on wrap", async () => {
    const text = "\t" + "x".repeat(160) + "\n".repeat(200);
    await show(text);
    scroll(2000);
    expect(panel.querySelector('[data-index="0"]')).toBeNull();
    expect(panel.firstElementChild?.getAttribute("style")).toContain("164ch");
    panel.scrollLeft = 100;
    await show(text, true);
    expect(panel.scrollLeft).toBe(0);
    expect(panel.scrollTop).toBe(2000);
    expect(panel.firstElementChild?.getAttribute("style")).not.toContain("164ch");
  });
});
