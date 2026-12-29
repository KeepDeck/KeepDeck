// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { installResizeObserver, pinListViewport } from "./virtualGeometry.test-support";
import { FixedList } from "./VirtualList";

it("appends to a long walk without re-reading its prefix and focuses an unmounted destination", () => {
  installResizeObserver();
  const restore = pinListViewport("walk", 200, 320, 20);
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const reads = vi.fn((index: number) => String(index));
  const more = vi.fn();
  const show = (length: number) => act(() => root.render(
    <FixedList className="walk" ariaLabel="History" rowHeight={20} initialTop={800000}
      items={{ length, at: reads }} itemKey={key => key} onReachEnd={more}
      render={(row, _i, tabIndex) => <button tabIndex={tabIndex}>{row}</button>} />,
  ));
  try {
    show(100000);
    const first = () => present(host.querySelector<HTMLButtonElement>('[tabindex="0"]'), "first visible");
    expect(first().textContent).toBe("40000");
    reads.mockClear();
    show(100128);
    expect(reads.mock.calls.length).toBeLessThan(40);
    expect(reads.mock.calls.every(([index]) => Math.abs(index - 40000) < 30)).toBe(true);
    expect(more).not.toHaveBeenCalled();
    act(() => first().dispatchEvent(new KeyboardEvent("keydown", { key: "End", bubbles: true })));
    expect(document.activeElement?.textContent).toBe("100127");
    expect(more).toHaveBeenCalledTimes(1);
    act(() => document.activeElement?.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowUp", bubbles: true })));
    expect(document.activeElement?.textContent).toBe("100126");
  } finally {
    act(() => root.unmount());
    restore();
    host.remove();
  }
});
