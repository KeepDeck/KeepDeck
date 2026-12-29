// @vitest-environment happy-dom
import { act, createRef } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { DiffView, type DiffMode, type LineChange, type StepChange } from "./DiffView";
import { installResizeObserver, pinListViewport } from "./virtualGeometry.test-support";
import { glyphRects } from "./codeGeometry.test-support";

describe("DiffView", () => {
  let panel: HTMLDivElement;
  let root: Root;
  let restore: () => void;
  const before = "before foo\r\n" + "same\n".repeat(200);
  const after = "after bar\n" + "same\n".repeat(200);
  const changes = [{ before: 0, after: 0, removed: 1, added: 1 }];

  beforeEach(() => {
    installResizeObserver();
    restore = pinListViewport("panel", 400, 800, 20);
    panel = document.body.appendChild(document.createElement("div"));
    panel.className = "panel";
    panel.tabIndex = 0;
    root = createRoot(panel);
  });

  afterEach(() => {
    act(() => root.unmount());
    panel.remove();
    restore();
  });

  function show(mode: DiffMode, left = before, right = after, edits: LineChange[] = changes, wrap = false) {
    return act(async () => {
      root.render(<DiffView before={left} after={right} changes={edits} scrollRef={{ current: panel }}
        lang={null} mode={mode} wrap={wrap} />);
    });
  }

  function key(key: string, target: HTMLElement = panel) {
    act(() => {
      target.dispatchEvent(new KeyboardEvent("keydown", { key, metaKey: target === panel, bubbles: true, cancelable: true }));
    });
  }

  function copy() {
    const clipboardData = new DataTransfer();
    panel.dispatchEvent(new ClipboardEvent("copy", { bubbles: true, cancelable: true, clipboardData }));
    return clipboardData.getData("text/plain");
  }

  it.each(["inline", "split"] as const)("reveals a distant edit once when the %s panel mounts", async (mode) => {
    const scrollRef = createRef<HTMLDivElement>();
    const prefix = "same\n".repeat(90);
    const edits = [{ before: 90, after: 90, removed: 1, added: 1 }];
    const render = (wrap: boolean) => act(async () => {
      root.render(<div className="panel" ref={scrollRef}>
        <DiffView before={prefix + before} after={prefix + after} changes={edits}
          lang={null} mode={mode} wrap={wrap} scrollRef={scrollRef} />
      </div>);
    });
    await render(false);
    const box = scrollRef.current;
    if (!box) throw new Error("Missing scroll panel");
    expect(box.scrollTop).toBeLessThanOrEqual(90 * 20);
    expect(box.scrollTop + box.clientHeight).toBeGreaterThanOrEqual(91 * 20);
    act(() => { box.dispatchEvent(new Event("scroll")); });
    expect(box.querySelector(".kd-diff__before")?.textContent).toContain("before foo");
    act(() => {
      box.scrollTop = 100;
      box.dispatchEvent(new Event("scroll"));
    });
    await render(true);
    await render(true);
    expect(box.scrollTop).toBe(100);
  });

  it.each(["inline", "split"] as const)("corrects the %s reveal after wrapped context is measured", async (mode) => {
    const scrollRef = createRef<HTMLDivElement>();
    const rect = Element.prototype.getBoundingClientRect;
    Element.prototype.getBoundingClientRect = function () {
      return this.matches(".kd-code--wrap .kd-code__row") && this.textContent?.includes("wide")
        ? new DOMRect(0, 0, 800, 260) : rect.call(this);
    };
    // The first window grows enough to move the edit outside overscan.
    // The line just before the edit grows only when its own window mounts.
    const wide = "wide" + " lorem".repeat(200) + "\n";
    const prefix = "same\n".repeat(10) + wide.repeat(2) + "same\n".repeat(77) + wide;
    const edits = [{ before: 90, after: 90, removed: 1, added: 1 }];
    for (const view of [mode, "hunks", mode] as const) {
      await act(async () => {
        root.render(<div className="panel" ref={scrollRef}>
          <DiffView before={prefix + before} after={prefix + after} changes={edits}
            lang={null} mode={view} wrap scrollRef={scrollRef} />
        </div>);
      });
      const box = scrollRef.current;
      if (!box) throw new Error("Missing scroll panel");
      // The first scroll mounts the estimated window, the second the corrected one.
      act(() => { box.dispatchEvent(new Event("scroll")); });
      act(() => { box.dispatchEvent(new Event("scroll")); });
      const row = box.querySelector(".kd-diff__before")?.closest<HTMLElement>(".kd-code__row");
      if (!row) throw new Error("Missing edit");
      const top = Number.parseFloat(row.style.top);
      expect(top).toBeGreaterThanOrEqual(box.scrollTop);
      expect(top + row.offsetHeight).toBeLessThanOrEqual(box.scrollTop + box.clientHeight);
    }
  });

  it("leaves a manual scroll alone while a wrapped edit is still mounting", async () => {
    const prefix = "same\n".repeat(90);
    await show("inline", prefix + before, prefix + after, [{ before: 90, after: 90, removed: 1, added: 1 }], true);
    act(() => {
      // The target stays mounted in overscan just below the visible window.
      panel.scrollTop = 1380;
      panel.dispatchEvent(new Event("scroll"));
    });
    expect(panel.scrollTop).toBe(1380);
  });

  it("reaches a distant deletion in one step with a selection already in place", async () => {
    const rect = Element.prototype.getBoundingClientRect;
    Element.prototype.getBoundingClientRect = function () {
      return this.matches('.kd-code--wrap [data-index="91"]') ? new DOMRect(0, 0, 800, 650) : rect.call(this);
    };
    const gap = "same\n".repeat(90) + "wide ".repeat(300) + "\n";
    const tail = "same\n".repeat(80);
    const step = createRef<StepChange>();
    await act(async () => {
      root.render(<DiffView before={"first\n" + gap + "deleted\n" + tail} after={gap + tail}
        changes={[{ before: 0, after: 0, removed: 1, added: 0 }, { before: 92, after: 91, removed: 1, added: 0 }]}
        lang={null} mode="inline" wrap scrollRef={{ current: panel }} stepRef={step} />);
    });
    key("a");
    act(() => { step.current?.(1); });
    act(() => { panel.dispatchEvent(new Event("scroll")); });
    act(() => { panel.dispatchEvent(new Event("scroll")); });
    const row = panel.querySelector<HTMLElement>("[data-current-change]");
    if (!row) throw new Error("Missing deletion");
    expect(row.textContent).toContain("deleted");
    const top = Number.parseFloat(row.style.top);
    expect(top).toBeGreaterThanOrEqual(panel.scrollTop);
    expect(top + row.offsetHeight).toBeLessThanOrEqual(panel.scrollTop + panel.clientHeight);
    expect(copy()).toBe(gap + tail);
  });

  it("keeps the visible edit when leaving collapsed hunks, even with another edit just above the viewport", async () => {
    const prefix = "same\n".repeat(80);
    const gap = "gap\n".repeat(100);
    const left = prefix + "old\n" + gap + "removed\n".repeat(30);
    const right = prefix + "new\n" + gap;
    const edits = [
      { before: 80, after: 80, removed: 1, added: 1 },
      { before: 181, after: 181, removed: 30, added: 0 },
    ];
    await show("hunks", left, right, edits);
    act(() => {
      // Start on the gap between the edits. Its row disappears in full context.
      panel.scrollTop = 9 * 20;
      panel.dispatchEvent(new Event("scroll"));
    });
    for (const mode of ["inline", "split"] as const) {
      await show(mode, left, right, edits);
      act(() => { panel.dispatchEvent(new Event("scroll")); });
      expect(panel.querySelector(".kd-diff__before")?.textContent).toContain("removed");
      expect(panel.scrollTop).toBeLessThanOrEqual(182 * 20);
      expect(panel.scrollTop + panel.clientHeight).toBeGreaterThan(182 * 20);
    }
  });

  it("keeps the active side through a failed search, a retry, and select all", async () => {
    await show("split");
    const start = panel.querySelector<HTMLElement>('[data-side="before"]');
    if (!start) throw new Error("Missing left side");
    act(() => { start.dispatchEvent(new MouseEvent("mousedown", { bubbles: true })); });
    act(() => { window.dispatchEvent(new MouseEvent("mouseup")); });
    key("f");
    const input = panel.querySelector("input");
    if (!input) throw new Error("Missing search");
    for (const query of ["fo", "foX", "fo", ""]) {
      act(() => {
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(input, query);
        input.dispatchEvent(new Event("input", { bubbles: true }));
      });
      if (query === "fo") expect(panel.querySelector("mark")?.textContent).toBe("fo");
    }
    key("Escape", input);
    key("a");
    expect(copy()).toBe(before);
    expect(panel.querySelector('[data-side="after"] mark')).toBeNull();
    for (const mode of ["inline", "hunks", "file", "split"] as const) {
      await show(mode);
      expect(copy()).toBe(before);
      expect(panel.querySelector('[data-side="before"] mark')?.textContent).toBe("before foo");
      expect(panel.querySelector('[data-side="after"] mark')).toBeNull();
    }
  });

  it("expands hidden context and uses one vertical range for long insertions", async () => {
    await show("hunks");
    const more = panel.querySelector("button");
    expect(more?.textContent).toBe("Show 197 unchanged lines");
    act(() => more?.click());
    expect(panel.querySelector("button")).toBeNull();
    expect(panel.scrollHeight).toBe(202 * 20);
    await show("split", "", "added\n".repeat(60000), [{ before: 0, removed: 0, after: 0, added: 60000 }]);
    expect(panel.scrollHeight).toBe(60000 * 20);
    expect(panel.querySelectorAll(".kd-diff__gap").length).toBeLessThan(42);
    expect(panel.querySelector('[data-side="after"]')?.textContent).toBe("added");
  });

  it("expands hidden context to reveal a search result", async () => {
    const suffix = "context\n".repeat(75) + "needle\n" + "context\n".repeat(75);
    await show("hunks", "a\n" + suffix, "b\n" + suffix);
    key("f");
    const input = panel.querySelector("input");
    if (!input) throw new Error("Missing search");
    act(() => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(input, "needle");
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    act(() => { panel.dispatchEvent(new Event("scroll")); });
    expect(panel.querySelector("mark")?.textContent).toBe("needle");
    expect(panel.querySelector(".kd-diff__expand")).toBeNull();
    await show("split", "a\n" + suffix, "b\n" + suffix);
    act(() => { panel.dispatchEvent(new Event("scroll")); });
    expect(panel.querySelector("mark")?.textContent).toBe("needle");
  });

  it.each(["before", "after"] as const)("remounts the wrapped origin on the %s side of Split", async side => {
    const tail = "abcd".repeat(150) + "\n" + "same\n".repeat(500);
    await show("split", "L" + tail, "R" + tail, changes, true);
    const rects = glyphRects((_, col) => new DOMRect(col % 4 * 10, Math.floor(col / 4) * 20, 10, 20));
    try {
      const selector = '[data-side="' + side + '"][data-line="0"]';
      const cell = panel.querySelector<HTMLElement>(selector);
      if (!cell) throw new Error("Missing first line");
      act(() => {
        cell.dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
        window.dispatchEvent(new MouseEvent("mouseup"));
      });
      act(() => { panel.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight" })); });
      act(() => {
        panel.scrollTop = 6000;
        panel.dispatchEvent(new Event("scroll"));
      });
      expect(panel.querySelector(selector)).toBeNull();
      act(() => { panel.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", shiftKey: true })); });
      expect(panel.scrollTop).toBe(0);
      act(() => { panel.dispatchEvent(new Event("scroll")); });
      expect(copy()).toBe("abcd");
      const next = panel.querySelector<HTMLElement>(selector + "[data-caret]");
      expect(next?.style.getPropertyValue("--kd-caret-x")).toBe("10px");
      expect(next?.style.getPropertyValue("--kd-caret-y")).toBe("20px");
    } finally {
      rects.mockRestore();
    }
  });

  it.each(["before", "after"] as const)("keeps the visual goal and command shortcuts on %s", async (side) => {
    // Four fragments, with a tab, emoji, combining accent and short third line.
    const tail = "\t😀éfXghij\r\n";
    await show("split", "ab" + tail, "12" + tail, changes, true);
    const rects = glyphRects((_, col) => {
      const positions = [0, 10, 20, 0, 0, 20, 20, 30, 0, 0, 10, 20, 30];
      const row = col < 3 ? 0 : col < 8 ? 1 : col < 9 ? 2 : 3;
      return new DOMRect(positions[col], row * 20, col >= 2 && col <= 4 ? 20 : 10, 20);
    });
    const press = (key: string, options: KeyboardEventInit = {}) => act(() => {
      panel.dispatchEvent(new KeyboardEvent("keydown", { key, ...options }));
    });
    try {
      const cell = panel.querySelector<HTMLElement>('[data-side="' + side + '"][data-line="0"]');
      if (!cell) throw new Error("Missing side");
      act(() => {
        cell.dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
        window.dispatchEvent(new MouseEvent("mouseup"));
      });
      press("ArrowRight");
      press("ArrowRight");
      expect(panel.querySelector("[data-caret]")).toBe(cell);
      expect(cell.style.getPropertyValue("--kd-caret-x")).toBe("20px");
      press("ArrowDown", { shiftKey: true });
      expect(copy()).toBe("\t😀");
      expect(cell.style.getPropertyValue("--kd-caret-y")).toBe("20px");
      press("ArrowDown", { shiftKey: true });
      expect(copy()).toBe("\t😀éfX");
      expect(cell.style.getPropertyValue("--kd-caret-x")).toBe("10px");
      expect(cell.style.getPropertyValue("--kd-caret-y")).toBe("40px");
      press("ArrowDown", { shiftKey: true });
      expect(copy()).toBe("\t😀éfXgh");
      expect(cell.style.getPropertyValue("--kd-caret-x")).toBe("20px");
      press("ArrowUp", { shiftKey: true });
      press("ArrowUp", { shiftKey: true });
      expect(copy()).toBe("\t😀");
      for (const command of [{ ctrlKey: true }, { metaKey: true }]) {
        press("ArrowDown", { ...command, shiftKey: true });
        expect(copy()).toBe(tail);
        expect(cell.style.getPropertyValue("--kd-caret-y")).toBe("60px");
        press("ArrowUp", { ...command, shiftKey: true });
        expect(copy()).toBe(side === "before" ? "ab" : "12");
        expect(panel.querySelectorAll("[data-caret]")).toHaveLength(1);
      }
    } finally {
      rects.mockRestore();
    }
  });

  it("continues at the same x when the next line is folded", async () => {
    const suffix = "context\n".repeat(12);
    await show("hunks", "old\n" + suffix, "new\n" + suffix, changes, true);
    const rects = glyphRects((_, col) => new DOMRect(col * 8, 0, 8, 20));
    try {
      const cell = panel.querySelector<HTMLElement>('[data-line="3"]');
      if (!cell) throw new Error("Missing context");
      act(() => {
        cell.dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
        window.dispatchEvent(new MouseEvent("mouseup"));
      });
      act(() => { panel.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight" })); });
      act(() => { panel.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", shiftKey: true })); });
      expect(copy()).toBe("ontext\nc");
      expect(panel.querySelector<HTMLElement>("[data-caret]")?.dataset.line).toBe("4");
    } finally {
      rects.mockRestore();
    }
  });

  it("starts keyboard selection on a visible deletion, not at the top of the other side", async () => {
    const prefix = "item\n".repeat(80);
    const suffix = "context\n".repeat(80);
    const edits = [{ before: 80, removed: 1, after: 80, added: 0 }];
    const display = (mode: DiffMode) => show(mode, prefix + "deleted\n" + suffix, prefix + suffix, edits);
    await display("file");
    expect(panel.scrollTop).toBe(0);
    await display("hunks");
    await display("inline");
    expect(panel.scrollTop + panel.clientHeight).toBeGreaterThan(1600);
    act(() => {
      panel.scrollTop = 1600;
      panel.dispatchEvent(new Event("scroll"));
    });
    act(() => {
      panel.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", shiftKey: true }));
    });
    expect(copy()).toBe("d");
    expect(panel.scrollTop).toBe(1600);
  });

  it("rejects stale context even with matching counts, detaching copy and select all", async () => {
    await show("inline", "z\nold\n", "z\nnew\n", [{ before: 1, after: 1, removed: 1, added: 1 }]);
    key("a");
    expect(copy()).toBe("z\nnew\n");
    await show("inline", "z\nold\n", "w\nnew\n", [{ before: 1, after: 1, removed: 1, added: 1 }]);
    expect(panel.querySelector('[role="alert"]')).not.toBeNull();
    key("a");
    expect(copy()).toBe("");
  });

  it("does not keep expanded regions across revisions", async () => {
    await show("hunks");
    act(() => panel.querySelector("button")?.click());
    expect(panel.querySelector(".kd-diff__expand")).toBeNull();
    await show("hunks", before.replace("before", "left"), after.replace("after", "right"));
    expect(panel.querySelector(".kd-diff__expand")).not.toBeNull();
  });

  it("aligns both columns below a tall replacement and handles an entirely deleted file", async () => {
    const rect = Element.prototype.getBoundingClientRect;
    Element.prototype.getBoundingClientRect = function () {
      return this.matches('.kd-code--wrap [data-index="0"]') ? new DOMRect(0, 0, 800, 80) : rect.call(this);
    };
    await show("split", "long\nend", "short\nend", changes, true);
    const second = panel.querySelector<HTMLElement>('[data-index="1"]');
    expect(second?.style.top).toBe("80px");
    expect(second?.querySelectorAll(".kd-code__text").length).toBe(2);
    await show("split", "old", "", [{ before: 0, removed: 1, after: 0, added: 0 }]);
    expect(panel.querySelector('[data-side="before"]')?.textContent).toBe("old");
    expect(panel.querySelector('[data-side="after"]')).toBeNull();
  });
});
