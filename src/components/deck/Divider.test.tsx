// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { Axis } from "../../ipc/generated/arrangement/Axis";
import { pointerEvent } from "../../ui/dragManager.test-support";
import { BAR_TIP_DELAY_MS } from "../../ui/TipButton";
import { Divider } from "./Divider";

const HINT = "Drag to resize · past the smallest size: minimize · double-click: equal sizes · ⌥-drag: this segment only";

describe("Divider", () => {
  let root: Root;
  const pressed = vi.fn();
  const doubled = vi.fn();

  beforeEach(() => {
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "the host element"));
    pressed.mockReset();
    doubled.mockReset();
  });

  afterEach(() => {
    act(() => root.unmount());
  });

  const render = (axis: Axis) =>
    act(() =>
      root.render(
        createElement(Divider, {
          // Plain lengths: the test DOM keeps them, where it drops the
          // calc() chains dividerStyle writes (held by its own tests).
          style: axis === "across" ? { left: "40px", top: "0px", height: "300px" } : { left: "0px", top: "120px", width: "200px" },
          axis,
          hint: HINT,
          onPointerDown: pressed,
          onDoubleClick: doubled,
        }),
      ),
    );
  const handle = () => present(document.querySelector<HTMLElement>(".deck__divider"), "the handle");

  it("is a separator across its line, its axis its modifier", () => {
    // A split across lays its parts side by side: the line between them runs down.
    render("across");
    expect(handle().getAttribute("role")).toBe("separator");
    expect(handle().getAttribute("aria-orientation")).toBe("vertical");
    expect(handle().className).toBe("deck__divider deck__divider--across");
    render("down");
    expect(handle().getAttribute("aria-orientation")).toBe("horizontal");
    expect(handle().className).toBe("deck__divider deck__divider--down");
  });

  it("stands where its style says", () => {
    render("across");
    expect([handle().style.left, handle().style.top, handle().style.height]).toEqual(["40px", "0px", "300px"]);
    render("down");
    expect([handle().style.left, handle().style.top, handle().style.width]).toEqual(["0px", "120px", "200px"]);
  });

  it("draws three dots in a zone the tip anchors on", () => {
    render("across");
    const zone = present(handle().querySelector<HTMLElement>(".deck__divider-zone"), "the zone");
    expect(zone.classList.contains("kd-tip__anchor")).toBe(true);
    expect(zone.querySelectorAll(".deck__divider-dot")).toHaveLength(3);
  });

  it("says its hint as the app's own tip once the pointer rests on it", () => {
    render("across");
    vi.useFakeTimers();
    try {
      const zone = present(handle().querySelector<HTMLElement>(".deck__divider-zone"), "the zone");
      act(() => void zone.dispatchEvent(new MouseEvent("mouseover", { bubbles: true })));
      expect(document.querySelector('[role="tooltip"]')).toBeNull();
      act(() => void vi.advanceTimersByTime(BAR_TIP_DELAY_MS));
      expect(document.querySelector('[role="tooltip"]')?.textContent).toBe(HINT);
    } finally {
      vi.useRealTimers();
    }
  });

  it("leaves the focus where it is on a press anywhere on it: the press's mousedown, which a browser moves the focus on, is cancelled", () => {
    render("across");
    const input = document.body.appendChild(document.createElement("textarea"));
    act(() => input.focus());
    const dot = present(handle().querySelector<HTMLElement>(".deck__divider-dot"), "a dot");
    for (const target of [handle(), dot]) {
      const press = new MouseEvent("mousedown", { bubbles: true, cancelable: true });
      act(() => void target.dispatchEvent(press));
      expect([press.defaultPrevented, document.activeElement]).toEqual([true, input]);
    }
  });

  it("hands a press and a double-click anywhere on it to its caller, and does nothing of its own", () => {
    render("down");
    const dot = present(handle().querySelector<HTMLElement>(".deck__divider-dot"), "a dot");
    act(() => void dot.dispatchEvent(pointerEvent("pointerdown", { clientX: 30, clientY: 122 })));
    expect(pressed).toHaveBeenCalledTimes(1);
    expect(pressed.mock.calls[0][0]).toMatchObject({ type: "pointerdown", clientX: 30, clientY: 122 });
    expect(doubled).not.toHaveBeenCalled();
    act(() => void handle().dispatchEvent(new MouseEvent("dblclick", { bubbles: true, altKey: true })));
    expect(doubled).toHaveBeenCalledTimes(1);
    expect(doubled.mock.calls[0][0]).toMatchObject({ type: "dblclick", altKey: true });
    expect(pressed).toHaveBeenCalledTimes(1);
  });
});
