// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { DiffView, type DiffMode, type LineChange } from "./DiffView";
import { installResizeObserver, pinListViewport } from "./virtualGeometry.test-support";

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
  });

  it("starts keyboard selection on a visible deletion, not at the top of the other side", async () => {
    const prefix = "item\n".repeat(80);
    const suffix = "context\n".repeat(80);
    await show("inline", prefix + "deleted\n" + suffix, prefix + suffix,
      [{ before: 80, removed: 1, after: 80, added: 0 }]);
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
