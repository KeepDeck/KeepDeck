// @vitest-environment happy-dom
import { act, createRef } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { installTokenWorker } from "@keepdeck/code-kit/testing";
import { CodeView } from "./CodeView";
import { installResizeObserver, pinListViewport } from "./virtualGeometry.test-support";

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
