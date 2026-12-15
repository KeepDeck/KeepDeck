// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";

const interval = vi.hoisted(() => vi.fn<() => Promise<number | null>>());
vi.mock("../ipc/window", () => ({ doubleClickInterval: interval }));

import { DOUBLE_CLICK_WINDOW_MS, useSingleClick } from "./useSingleClick";

let click: (event: { detail: number }) => void;
let single: ReturnType<typeof vi.fn<() => void>>;

function Probe({ live }: { live: boolean }) {
  click = useSingleClick(single, live);
  return null;
}

/** The OS's answer, held until the test gives it. */
function heldAnswer(): (ms: number | null) => Promise<void> {
  let answer: (ms: number | null) => void = () => {};
  interval.mockReturnValueOnce(new Promise((resolve) => (answer = resolve)));
  return async (ms) => {
    answer(ms);
    await vi.advanceTimersByTimeAsync(0);
  };
}

describe("useSingleClick", () => {
  let root: Root;
  const render = (live: boolean) => act(() => root.render(createElement(Probe, { live })));

  beforeEach(() => {
    vi.useFakeTimers();
    interval.mockReset();
    interval.mockResolvedValue(null);
    single = vi.fn<() => void>();
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "the host element"));
    render(true);
  });
  afterEach(() => {
    act(() => root.unmount());
    vi.useRealTimers();
  });

  it("runs a click that stood alone once the window for a second one has passed, not before", async () => {
    click({ detail: 1 });
    await vi.advanceTimersByTimeAsync(DOUBLE_CLICK_WINDOW_MS - 1);
    expect(single).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    expect(single).toHaveBeenCalledOnce();
  });

  it("waits out the person's own double-click window, as the OS has it set at the click", async () => {
    interval.mockResolvedValue(DOUBLE_CLICK_WINDOW_MS + 300);
    click({ detail: 1 });
    await vi.advanceTimersByTimeAsync(DOUBLE_CLICK_WINDOW_MS + 299);
    expect(single).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    expect(single).toHaveBeenCalledOnce();
  });

  it("counts the window from the click, not from the OS's answer", async () => {
    const answer = heldAnswer();
    click({ detail: 1 });
    await vi.advanceTimersByTimeAsync(200);
    await answer(DOUBLE_CLICK_WINDOW_MS + 300);
    await vi.advanceTimersByTimeAsync(DOUBLE_CLICK_WINDOW_MS + 99);
    expect(single).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    expect(single).toHaveBeenCalledOnce();
  });

  it("runs nothing for the clicks of a double click: its own dblclick has them", async () => {
    click({ detail: 1 });
    click({ detail: 2 });
    await vi.advanceTimersByTimeAsync(DOUBLE_CLICK_WINDOW_MS * 2);
    expect(single).not.toHaveBeenCalled();
  });

  it("runs nothing for a double click whose second click came before the OS's answer to the first", async () => {
    const answer = heldAnswer();
    click({ detail: 1 });
    click({ detail: 2 });
    await answer(DOUBLE_CLICK_WINDOW_MS);
    await vi.advanceTimersByTimeAsync(DOUBLE_CLICK_WINDOW_MS * 2);
    expect(single).not.toHaveBeenCalled();
  });

  it("runs a click no pointer made at once: a key on the button has no second click coming", () => {
    click({ detail: 0 });
    expect(single).toHaveBeenCalledOnce();
  });

  it("drops a click still waiting the moment its control stops being live — a rename begun, its page off screen", async () => {
    click({ detail: 1 });
    await vi.advanceTimersByTimeAsync(0);
    render(false);
    await vi.advanceTimersByTimeAsync(DOUBLE_CLICK_WINDOW_MS);
    expect(single).not.toHaveBeenCalled();
  });

  it("drops a click whose control stopped being live before the OS answered", async () => {
    const answer = heldAnswer();
    click({ detail: 1 });
    render(false);
    await answer(DOUBLE_CLICK_WINDOW_MS);
    await vi.advanceTimersByTimeAsync(DOUBLE_CLICK_WINDOW_MS);
    expect(single).not.toHaveBeenCalled();
  });

  it("runs nothing for a click on a control that is not live", async () => {
    render(false);
    click({ detail: 1 });
    click({ detail: 0 });
    await vi.advanceTimersByTimeAsync(DOUBLE_CLICK_WINDOW_MS);
    expect(single).not.toHaveBeenCalled();
  });

  it("drops a click still waiting when its control leaves the page", async () => {
    click({ detail: 1 });
    act(() => root.unmount());
    await vi.advanceTimersByTimeAsync(DOUBLE_CLICK_WINDOW_MS);
    expect(single).not.toHaveBeenCalled();
    root = createRoot(present(document.getElementById("host"), "the host element"));
  });
});
