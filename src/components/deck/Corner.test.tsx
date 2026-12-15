// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { pointerEvent } from "../../ui/dragManager.test-support";
import { BAR_TIP_DELAY_MS } from "../../ui/TipButton";
import { Corner } from "./Corner";

const HINT = "Double-click: equal · ⌥-drag: these segments only";

describe("Corner", () => {
  let root: Root;
  const pressed = vi.fn();
  const doubled = vi.fn();

  beforeEach(() => {
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "the host element"));
    pressed.mockReset();
    doubled.mockReset();
    act(() =>
      root.render(
        createElement(Corner, {
          // Plain lengths: the test DOM keeps them, where it drops the
          // calc() chains cornerPlaces writes (held by its own tests).
          style: { left: "40px", top: "120px" },
          hint: HINT,
          onPointerDown: pressed,
          onDoubleClick: doubled,
        }),
      ),
    );
  });

  afterEach(() => {
    act(() => root.unmount());
  });

  const handle = () => present(document.querySelector<HTMLElement>(".deck__corner"), "the handle");
  const zone = () => present(handle().querySelector<HTMLElement>(".deck__corner-zone"), "the zone");

  it("is the corner's handle, standing where its style says", () => {
    expect(handle().className).toBe("deck__corner");
    expect([handle().style.left, handle().style.top]).toEqual(["40px", "120px"]);
  });

  it("is hidden from assistive technology: a pointer's handle, the dividers that meet there are what it moves", () => {
    expect(handle().getAttribute("aria-hidden")).toBe("true");
  });

  it("draws no mark: its zone, the tip's anchor, is empty", () => {
    expect(zone().classList.contains("kd-tip__anchor")).toBe(true);
    expect(zone().childElementCount).toBe(0);
  });

  it("says its hint as the app's own tip once the pointer rests on it", () => {
    vi.useFakeTimers();
    try {
      act(() => void zone().dispatchEvent(new MouseEvent("mouseover", { bubbles: true })));
      expect(document.querySelector('[role="tooltip"]')).toBeNull();
      act(() => void vi.advanceTimersByTime(BAR_TIP_DELAY_MS));
      expect(document.querySelector('[role="tooltip"]')?.textContent).toBe(HINT);
    } finally {
      vi.useRealTimers();
    }
  });

  it("leaves the focus where it is on a press anywhere on it: the press's mousedown, which a browser moves the focus on, is cancelled", () => {
    const input = document.body.appendChild(document.createElement("textarea"));
    act(() => input.focus());
    for (const target of [handle(), zone()]) {
      const press = new MouseEvent("mousedown", { bubbles: true, cancelable: true });
      act(() => void target.dispatchEvent(press));
      expect([press.defaultPrevented, document.activeElement]).toEqual([true, input]);
    }
  });

  it("hands a press and a double-click anywhere on it to its caller, and does nothing of its own", () => {
    act(() => void zone().dispatchEvent(pointerEvent("pointerdown", { clientX: 42, clientY: 123 })));
    expect(pressed).toHaveBeenCalledTimes(1);
    expect(pressed.mock.calls[0][0]).toMatchObject({ type: "pointerdown", clientX: 42, clientY: 123 });
    expect(doubled).not.toHaveBeenCalled();
    act(() => void handle().dispatchEvent(new MouseEvent("dblclick", { bubbles: true, altKey: true })));
    expect(doubled).toHaveBeenCalledTimes(1);
    expect(doubled.mock.calls[0][0]).toMatchObject({ type: "dblclick", altKey: true });
    expect(pressed).toHaveBeenCalledTimes(1);
  });
});
