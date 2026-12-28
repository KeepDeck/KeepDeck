// @vitest-environment happy-dom
import { act } from "react";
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
