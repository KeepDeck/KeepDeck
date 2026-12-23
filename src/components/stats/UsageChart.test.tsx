// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { UsageStep } from "../../ipc/generated/usage/UsageStep";
import { usageChartView } from "../../presentation/stats/usageChartView";
import { timelineOf } from "../../presentation/stats/usageQuestions";
import { overviewReply, sumOf } from "../../presentation/stats/usageReply.testSupport";
import { UsageChart } from "./UsageChart";

/** The library itself draws here, in a box of a size of its own: that a bar
 * can be pressed, and that its card opens for the keyboard, is between the
 * two. */
describe("the chart's bars", () => {
  let root: Root;
  const opened = vi.fn();

  beforeEach(() => {
    vi.clearAllMocks();
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 752, 240));
    vi.spyOn(SVGElement.prototype, "getBoundingClientRect").mockImplementation(function (this: SVGElement) {
      const of = (name: string) => Number(this.getAttribute(name));
      return new DOMRect(of("x"), of("y"), of("width"), of("height"));
    });
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "the host"));
  });
  afterEach(() => {
    act(() => root.unmount());
    vi.restoreAllMocks();
  });

  const step = (day: string, hour: UsageStep["hour"] = null): UsageStep => ({ day, hour, sum: sumOf({ input: 5 }), agents: [{ agent: "claude", amount: 5 }] });
  const draw = async (steps: UsageStep[]) => {
    const view = usageChartView(present(timelineOf(overviewReply({ steps })), "a timeline"), new Map(), "2026-12-19");
    await act(async () => root.render(createElement(UsageChart, { view, onOpenDay: opened })));
  };
  const DAYS = ["2026-12-18", "2026-12-19", "2026-12-20", "2026-12-21", "2026-12-22"].map((day) => step(day));
  const bars = () => [...document.querySelectorAll<SVGElement>('rect[role="button"]')];
  const key = (name: string, repeat = false) =>
    act(async () => void document.activeElement?.dispatchEvent(new KeyboardEvent("keydown", { key: name, repeat, bubbles: true, cancelable: true })));

  it("open their day by a press, each in its own place, but one before the first record", async () => {
    await draw(DAYS);
    expect(bars().map((bar) => bar.getAttribute("aria-label")?.slice(0, 11))).toEqual(["Sat, Dec 19", "Sun, Dec 20", "Mon, Dec 21", "Tue, Dec 22"]);
    expect(bars().map((bar) => [bar.getAttribute("x"), bar.getAttribute("width")])).toEqual([["192", "140"], ["332", "140"], ["472", "140"], ["612", "140"]]);
    act(() => void bars()[1]?.dispatchEvent(new MouseEvent("click", { bubbles: true, detail: 1 })));
    expect(opened).toHaveBeenCalledExactlyOnceWith("2026-12-20", false);
  });

  it("are one stop of the keyboard, the last first, moved by the arrows, with the card of the one it is on", async () => {
    await draw(DAYS);
    const stops = () => bars().map((bar) => bar.tabIndex);
    const card = () => document.querySelector(".stats__chart-tip b")?.textContent;
    expect(stops()).toEqual([-1, -1, -1, 0]);
    await act(async () => bars()[3]?.focus());
    await key("ArrowLeft");
    expect([stops(), document.activeElement === bars()[2]]).toEqual([[-1, -1, 0, -1], true]);
    await key("Enter", true);
    expect(opened).not.toHaveBeenCalled();
    await key("Enter");
    expect(opened).toHaveBeenCalledExactlyOnceWith("2026-12-21", true);
    await vi.waitFor(() => expect(card()).toBe("Mon, Dec 21, 2026"));
    await act(async () => bars()[2]?.blur());
    await vi.waitFor(() => expect(card()).toBeUndefined());
  });

  it("are not to be pressed where they are hours", async () => {
    await draw([9, 10].map((hour) => step("2026-12-22", { hour, again: false })));
    expect(document.querySelectorAll(".recharts-bar-rectangle").length).toBeGreaterThan(0);
    expect(bars()).toEqual([]);
  });
});
