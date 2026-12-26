// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import type { WindowStanding } from "../../ipc/generated/limits/WindowStanding";
import { HOUR, LIMITS_NOW as NOW, MINUTE, windowStanding } from "../../presentation/usage/limits.testSupport";
import { burnPlot } from "../../presentation/usage/burnPlot";
import { WindowBurn } from "./WindowBurn";
import { present } from "@keepdeck/plugin-api/testing";
import { instanceOf } from "../../testing/values.test-support";

const reading = (ago: number, usedPct: number) => ({ at: NOW - ago * MINUTE, usedPct });
const READINGS = [reading(40, 50.4), reading(30, 53.3), reading(20, 56.2), reading(10, 59.1), reading(0, 62)];
/** A window two hours from its limit, read five times. */
const WINDOW = windowStanding({
  usedPct: 62,
  resetsAt: NOW + 155 * MINUTE,
  observed: READINGS,
  forecast: { kind: "out", outAt: NOW + 2 * HOUR, urgency: "warn" },
  paceEnds: { at: NOW + 2 * HOUR, usedPct: 100 },
});

describe("WindowBurn", () => {
  let root: Root;
  let host: HTMLDivElement;
  let plotLeft: number;
  let plotTop: number;

  /** The surface settles the geometry, so the test does as the panel. */
  const render = (over: Partial<WindowStanding> = {}, now = NOW) => {
    act(() =>
      root.render(createElement(WindowBurn, { stroke: "#3987e5", geometry: burnPlot({ ...WINDOW, ...over }, now), now })),
    );
    const plot = host.querySelector<HTMLElement>(".usage-burn__plot");
    if (plot === null) return null;
    plot.getBoundingClientRect = () =>
      ({
        top: plotTop,
        right: plotLeft + 200,
        bottom: plotTop + 20,
        left: plotLeft,
        width: 200,
        height: 20,
        x: plotLeft,
        y: plotTop,
        toJSON: () => ({}),
      });
    return plot;
  };

  beforeEach(() => {
    document.body.innerHTML = "<div id='host'></div>";
    host = instanceOf(document.getElementById("host"), HTMLDivElement, "host");
    root = createRoot(host);
    plotLeft = 20;
    plotTop = 100;
  });

  afterEach(() => {
    act(() => root.unmount());
    document.body.innerHTML = "";
  });

  it.each([
    [22, "Observed"],
    [180, "Projected"],
  ] as const)(
    "inspects the curve at %spx with the shared portaled tooltip",
    (clientX, expectedKind) => {
      const plot = present(render(), "the rendered output");

      act(() =>
        plot.dispatchEvent(
          new MouseEvent("mousemove", {
            bubbles: true,
            clientX,
            clientY: 115,
          }),
        ),
      );

      const tooltip = present(document.querySelector<HTMLElement>("[role='tooltip']"), "the [role='tooltip'] element");
      expect(tooltip.parentElement).toBe(document.body);
      expect(tooltip.dataset.kind).toBe(expectedKind.toLowerCase());
      expect(tooltip.textContent).toContain(expectedKind);
      expect(tooltip.textContent).toContain("% used");
      // The SAME clock the edge label under the plot speaks. It used to go
      // through the UTC bucket formatter, so one widget named one moment in
      // two timezones — half-hour offsets made that a visible contradiction.
      expect(tooltip.textContent).toMatch(/\d{2}:\d{2}/);
      expect(tooltip.textContent).not.toContain("UTC");
      expect(plot.querySelector(".usage-burn__cursor")).not.toBeNull();
      expect(plot.querySelector(".usage-burn__dot--active")).not.toBeNull();

      act(() =>
        plot.dispatchEvent(new MouseEvent("mouseout", { bubbles: true })),
      );
      expect(document.querySelector("[role='tooltip']")).toBeNull();
    },
  );

  it("gives the sparkline no ceiling or floor label to contradict", () => {
    // Which is exactly why its scale is the data's rather than the limit's:
    // there is nothing on it disclosing what the frame means.
    render();
    expect(host.querySelector(".usage-burn")?.textContent).toBe("");
  });

  it("ends the pointer's inspection when the page scrolls — the card does not stay behind", () => {
    const plot = present(render(), "the rendered output");
    act(() => plot.dispatchEvent(new MouseEvent("mousemove", { bubbles: true, clientX: 100, clientY: 115 })));
    expect(document.querySelector("[role='tooltip']")).not.toBeNull();
    act(() => globalThis.window.dispatchEvent(new Event("scroll")));
    expect(document.querySelector("[role='tooltip']")).toBeNull();
    // A nested scroller's scroll does not bubble: caught all the same.
    act(() => plot.dispatchEvent(new MouseEvent("mousemove", { bubbles: true, clientX: 100, clientY: 115 })));
    expect(document.querySelector("[role='tooltip']")).not.toBeNull();
    act(() => host.dispatchEvent(new Event("scroll", { bubbles: false })));
    expect(document.querySelector("[role='tooltip']")).toBeNull();
    // Focus's inspection stays through a scroll, and follows the plot.
    act(() => plot.focus());
    act(() => globalThis.window.dispatchEvent(new Event("scroll")));
    expect(document.querySelector("[role='tooltip']")).not.toBeNull();
  });

  it("walks the inspection with the arrow keys from the newest reading", () => {
    const plot = present(render(), "the rendered output");
    act(() => plot.focus());
    const first = document.querySelector("[role='tooltip']")?.textContent;
    act(() => plot.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true })));
    const moved = present(document.querySelector<HTMLElement>("[role='tooltip']"), "the tooltip");
    // One step right of the newest reading is the projection — and it is
    // read aloud, not only drawn.
    expect(moved.dataset.kind).toBe("projected");
    expect(moved.textContent).not.toBe(first);
    expect(host.querySelector("[role='status']")?.textContent).toMatch(/Projected, \d+% used$/);
    act(() => plot.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
    expect(document.querySelector("[role='tooltip']")).toBeNull();
  });

  it("marks the run-out in its colour, and in none when it is too close to the reset", () => {
    const dot = () => host.querySelector(".usage-burn__dot")?.className;
    render();
    expect(dot()).toBe("usage-burn__dot usage-burn__dot--warn");
    render({ forecast: { kind: "out", outAt: NOW + 2 * HOUR, urgency: "tooClose" } });
    expect(dot()).toBe("usage-burn__dot");
  });

  it("keeps a quiet window off its own axis line in the 20px sparkline", () => {
    // The popover is 20px tall with 2px of padding: on the limit scale a
    // 10%-used window sat 1.6px above the floor grid line, inside the two
    // strokes' combined width, and the curve vanished into the axis.
    const quiet = READINGS.map(({ at }) => ({ at, usedPct: 10 }));
    const plot = present(render({ observed: quiet, usedPct: 10, forecast: { kind: "idle" }, paceEnds: null }), "the rendered output");
    const points = present(present(plot
      .querySelector("polyline"), "the polyline element")
      .getAttribute("points"), "the polyline element")
      .split(" ")
      .map((pair) => Number(pair.split(",")[1]));
    // The floor of a 20px plot with PAD 2 is y=18.
    for (const y of points) expect(y).toBeLessThan(16);
  });

  it("exposes the latest observed value immediately on keyboard focus", () => {
    const plot = present(render(), "the rendered output");

    act(() => plot.focus());

    const tooltip = present(document.querySelector<HTMLElement>("[role='tooltip']"), "the [role='tooltip'] element");
    expect(tooltip.dataset.kind).toBe("observed");
    expect(tooltip.textContent).toContain("Observed");
    expect(plot.getAttribute("aria-describedby")).toBe(tooltip.id);

    act(() => plot.blur());
    expect(document.querySelector("[role='tooltip']")).toBeNull();
  });

  it("rederives an open inspection when geometry updates", () => {
    const plot = present(render(), "the rendered output");
    act(() => plot.focus());
    expect(document.querySelector("[role='tooltip']")?.textContent).toContain(
      "62%",
    );

    const later = NOW + 10 * MINUTE;
    render({ usedPct: 80, observed: [...READINGS, { at: later, usedPct: 80 }] }, later);

    expect(document.querySelector("[role='tooltip']")?.textContent).toContain(
      "80%",
    );
  });

  it("discards inspection state while geometry is unavailable", () => {
    const plot = present(render(), "the rendered output");
    act(() => plot.focus());
    expect(document.querySelector("[role='tooltip']")).not.toBeNull();

    expect(render({ observed: READINGS.slice(-1) })).toBeNull();
    expect(document.querySelector("[role='tooltip']")).toBeNull();

    expect(render({ observed: READINGS.slice(-2) })).not.toBeNull();
    expect(document.querySelector("[role='tooltip']")).toBeNull();
  });

  it("keeps inspection open while either hover or focus remains", () => {
    const plot = present(render(), "the rendered output");
    act(() => {
      plot.focus();
      plot.dispatchEvent(
        new MouseEvent("mousemove", {
          bubbles: true,
          clientX: 100,
          clientY: 115,
        }),
      );
    });

    act(() =>
      plot.dispatchEvent(new MouseEvent("mouseout", { bubbles: true })),
    );
    expect(document.querySelector("[role='tooltip']")).not.toBeNull();

    act(() => {
      plot.dispatchEvent(
        new MouseEvent("mousemove", {
          bubbles: true,
          clientX: 100,
          clientY: 115,
        }),
      );
      plot.blur();
    });
    expect(document.querySelector("[role='tooltip']")).not.toBeNull();

    act(() =>
      plot.dispatchEvent(new MouseEvent("mouseout", { bubbles: true })),
    );
    expect(document.querySelector("[role='tooltip']")).toBeNull();
  });

  it("remeasures a focused plot when an ancestor scrolls", () => {
    const plot = present(render(), "the rendered output");
    act(() => plot.focus());
    const initialLeft =
      present(document.querySelector<HTMLElement>("[role='tooltip']"), "the [role='tooltip'] element").style.left;

    plotLeft = 80;
    act(() => globalThis.window.dispatchEvent(new Event("scroll")));

    expect(
      present(document.querySelector<HTMLElement>("[role='tooltip']"), "the [role='tooltip'] element").style.left,
    ).not.toBe(initialLeft);
  });
});
