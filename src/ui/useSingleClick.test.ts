// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { DOUBLE_CLICK_WINDOW_MS, useSingleClick } from "./useSingleClick";
import { present } from "@keepdeck/plugin-api/testing";

let click: (event: { detail: number }) => void;
let single: ReturnType<typeof vi.fn<() => void>>;

function Probe() {
  click = useSingleClick(single);
  return null;
}

describe("useSingleClick", () => {
  let root: Root;

  beforeEach(() => {
    vi.useFakeTimers();
    single = vi.fn<() => void>();
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "the host element"));
    act(() => root.render(createElement(Probe)));
  });
  afterEach(() => {
    act(() => root.unmount());
    vi.useRealTimers();
  });

  it("runs a click that stood alone once the window for a second one has passed, not before", () => {
    click({ detail: 1 });
    vi.advanceTimersByTime(DOUBLE_CLICK_WINDOW_MS - 1);
    expect(single).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(single).toHaveBeenCalledOnce();
  });

  it("runs nothing for the clicks of a double click: its own dblclick has them", () => {
    click({ detail: 1 });
    click({ detail: 2 });
    vi.advanceTimersByTime(DOUBLE_CLICK_WINDOW_MS * 2);
    expect(single).not.toHaveBeenCalled();
  });

  it("runs a click no pointer made at once: a key on the button has no second click coming", () => {
    click({ detail: 0 });
    expect(single).toHaveBeenCalledOnce();
  });

  it("drops a click still waiting when its control leaves the page", () => {
    click({ detail: 1 });
    act(() => root.unmount());
    vi.advanceTimersByTime(DOUBLE_CLICK_WINDOW_MS);
    expect(single).not.toHaveBeenCalled();
    root = createRoot(present(document.getElementById("host"), "the host element"));
  });
});
