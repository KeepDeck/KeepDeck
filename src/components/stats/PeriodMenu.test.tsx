// @vitest-environment happy-dom
import { act, createElement, useRef, useState } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { localDayNamed } from "../../presentation/stats/calendar";
import { periodMenuView } from "../../presentation/stats/dayPicker";
import type { StatsPeriod } from "../../presentation/stats/statsPeriods";
import { PeriodMenu } from "./PeriodMenu";

const DAYS = { first: localDayNamed("2026-10-14"), last: localDayNamed("2026-12-23") };
const days = (first: string, last: string): StatsPeriod => ({ kind: "days", first: localDayNamed(first), last: localDayNamed(last) });

/** The menu over a period its owner keeps; which day a press or a key goes
 * to is dayPicker's own suite. */
describe("the period menu", () => {
  let root: Root;
  const picked = vi.fn<(period: StatsPeriod) => void>();
  const outside = vi.fn();

  function Owner() {
    const [period, setPeriod] = useState<StatsPeriod>(7);
    const buttonRef = useRef<HTMLButtonElement | null>(null);
    const onPick = (next: StatsPeriod) => {
      picked(next);
      setPeriod(next);
    };
    return createElement("div", { onKeyDown: outside }, createElement(PeriodMenu, { menu: periodMenuView(period, DAYS.last, false), period, days: DAYS, onPick, buttonRef }));
  }

  beforeEach(() => {
    vi.clearAllMocks();
    document.body.innerHTML = "<div id='host'></div><button id='elsewhere'></button>";
    root = createRoot(present(document.getElementById("host"), "the host"));
    act(() => root.render(createElement(Owner)));
  });
  afterEach(() => act(() => root.unmount()));

  const button = () => present(document.querySelector<HTMLButtonElement>(".stats__period .dropdown__button"), "the button");
  const panel = () => document.querySelector<HTMLElement>('[role="dialog"]');
  const named = (label: string) =>
    present([...(panel()?.querySelectorAll("button") ?? [])].find((one) => one.getAttribute("aria-label") === label || one.textContent === label), label);
  const click = (target: HTMLElement, detail = 1) => act(() => void target.dispatchEvent(new MouseEvent("click", { bubbles: true, detail })));
  const key = (name: string) => {
    const event = new KeyboardEvent("keydown", { key: name, bubbles: true, cancelable: true });
    act(() => void document.activeElement?.dispatchEvent(event));
    return event;
  };
  const focused = () => document.activeElement?.getAttribute("aria-label") ?? document.activeElement?.textContent;

  it("is named by what is picked, and opens on the last day of it with the focus there", () => {
    expect([button().getAttribute("aria-label"), button().getAttribute("aria-expanded"), panel()]).toEqual(["Period: 7 days", "false", null]);
    click(button());
    expect([button().getAttribute("aria-expanded"), focused()]).toEqual(["true", "Wed, Dec 23, 2026"]);
    click(button());
    expect(panel()).toBeNull();
  });

  it("shows a day by the first press and all between by the second, which closes it", () => {
    click(button());
    click(named("Mon, Dec 14, 2026"));
    expect([picked.mock.lastCall?.[0], button().textContent, focused()]).toEqual([days("2026-12-14", "2026-12-14"), "14 Dec", "Mon, Dec 14, 2026"]);
    act(() => void named("Thu, Dec 10, 2026").dispatchEvent(new MouseEvent("mouseover", { bubbles: true })));
    expect(panel()?.querySelectorAll(".stats__day--in")).toHaveLength(5);
    click(named("Tue, Dec 8, 2026"));
    expect([picked.mock.lastCall?.[0], button().textContent, panel()]).toEqual([days("2026-12-08", "2026-12-14"), "8 – 14 Dec", null]);
    expect(document.activeElement).toBe(button());
  });

  it("picks a ready period at once", () => {
    click(button());
    expect(named("7 days").getAttribute("aria-pressed")).toBe("true");
    click(named("30 days"));
    expect([picked.mock.calls, panel(), document.activeElement]).toEqual([[[30]], null, button()]);
  });

  it("is walked by the keys, over the month's edge too, and keeps them from what is around it", () => {
    click(button(), 0);
    expect(key("PageUp").defaultPrevented).toBe(true);
    expect([focused(), panel()?.querySelector("b")?.textContent]).toEqual(["Mon, Nov 23, 2026", "November 2026"]);
    key("ArrowUp");
    expect(focused()).toBe("Mon, Nov 16, 2026");
    act(() => named("Today").focus());
    key("ArrowUp");
    expect(focused()).toBe("All");
    expect(outside).not.toHaveBeenCalled();
    // Tab is the browser's, and the dialog's around it.
    expect(key("Tab").defaultPrevented).toBe(false);
    expect(outside).toHaveBeenCalledOnce();
    expect(panel()).not.toBeNull();
  });

  it("scrolls in a low window: to the day that takes the focus, and by its own bar", () => {
    const focus = vi.spyOn(HTMLElement.prototype, "focus");
    try {
      click(button(), 0);
      key("ArrowUp");
      expect(focus.mock.calls.length).toBeGreaterThan(1);
      expect(focus.mock.calls.some(([how]) => how?.preventScroll)).toBe(false);
    } finally {
      focus.mockRestore();
    }
    const press = (target: Element) => {
      const event = new MouseEvent("mousedown", { bubbles: true, cancelable: true });
      act(() => void target.dispatchEvent(event));
      return event.defaultPrevented;
    };
    expect([press(named("Today")), press(present(panel(), "the panel"))]).toEqual([true, false]);
  });

  it("closes alone on Escape, with the focus back on the button, and picks nothing", () => {
    click(button());
    key("Escape");
    expect([panel(), document.activeElement, picked.mock.calls]).toEqual([null, button(), []]);
    expect(outside).not.toHaveBeenCalled();
  });

  it("closes on a press outside", () => {
    click(button());
    act(() => void present(document.getElementById("elsewhere"), "elsewhere").dispatchEvent(new Event("pointerdown", { bubbles: true })));
    expect(panel()).toBeNull();
  });

  it("turns the month, and moves the focus on to a day where an arrow has nowhere left to go", () => {
    click(button());
    act(() => named("Earlier month").focus());
    click(named("Earlier month"), 0);
    expect([focused(), panel()?.querySelector("b")?.textContent]).toEqual(["Earlier month", "November 2026"]);
    click(named("Earlier month"), 0);
    expect(named("Earlier month").disabled).toBe(true);
    expect(focused()).toBe("Sat, Oct 31, 2026");
    expect(named("Tue, Oct 13, 2026").disabled).toBe(true);
  });
});
