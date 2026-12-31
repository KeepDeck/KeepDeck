// @vitest-environment happy-dom
import { act, createRef } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { installResizeObserver, pinListViewport } from "./virtualGeometry.test-support";
import { FixedList } from "./VirtualList";

it("repositions a replacement before paint without recycling a keyed, focused row", () => {
  installResizeObserver();
  const restore = pinListViewport("revisions", 180, 320, 20);
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  const inner = createRef<HTMLUListElement>();
  const show = (revision: number, top: number, length = 200) => act(() => root.render(
    <FixedList className="revisions" ariaLabel="Revisions" rowHeight={20} revision={revision}
      initialTop={top} listRef={inner} items={{ length, at: i => String(i - revision) }} itemKey={key => key}
      render={(row, _i, tabIndex) => <button tabIndex={tabIndex}>{row}</button>} />,
  ));
  try {
    show(0, 1003);
    const list = present(host.querySelector<HTMLElement>(".revisions"), "list");
    const focus = present(list.querySelector<HTMLElement>('[data-index="50"] button'), "first row");
    focus.focus();
    // The new index is outside the previous render window.
    show(32, 1643);
    expect(list.scrollTop).toBe(1643);
    expect(document.activeElement).toBe(focus);
    expect(inner.current?.querySelector('[data-index="82"] button')).toBe(focus);
    show(32, 0, 300);
    expect(list.scrollTop).toBe(1643);
    show(33, 0);
    expect(list.scrollTop).toBe(0);
    expect(inner.current?.querySelector('[data-index="0"]')).not.toBeNull();
  } finally {
    act(() => root.unmount());
    host.remove();
    restore();
  }
});

it("reveals a newly available selection without moving focus or pinning later scrolls", () => {
  installResizeObserver();
  const restore = pinListViewport("files", 200, 320, 20);
  const host = document.body.appendChild(document.createElement("div"));
  const control = document.body.appendChild(document.createElement("button"));
  const root = createRoot(host);
  const show = (length: number, revealIndex?: number) => act(() => root.render(
    <FixedList className="files" ariaLabel="Files" rowHeight={20} revealIndex={revealIndex} focusOnClear
      items={{ length, at: index => String(index) }} itemKey={key => key}
      render={(row, _i, tabIndex) => <button tabIndex={tabIndex}>{row}</button>} />,
  ));
  try {
    control.focus();
    show(100, 100);
    const list = present(host.querySelector<HTMLElement>(".files"), "files");
    expect(list.scrollTop).toBe(0);
    show(101, 100);
    expect(list.scrollTop).toBe(1820);
    expect(list.querySelector('[data-index="100"]')?.textContent).toBe("100");
    expect(document.activeElement).toBe(control);
    show(101, 94);
    expect(list.scrollTop).toBe(1820);
    show(101, 12);
    expect(list.scrollTop).toBe(240);
    act(() => {
      list.scrollTop = 800;
      list.dispatchEvent(new Event("scroll"));
    });
    show(200, 12);
    expect(list.scrollTop).toBe(800);
    expect(document.activeElement).toBe(control);
    expect(list.querySelector('[data-index="12"]')).toBeNull();
    show(200);
    expect(list.scrollTop).toBe(240);
    expect(document.activeElement?.textContent).toBe("12");
    control.focus();
    show(300);
    expect(document.activeElement).toBe(control);
  } finally {
    act(() => root.unmount());
    restore();
    host.remove();
    control.remove();
  }
});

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
