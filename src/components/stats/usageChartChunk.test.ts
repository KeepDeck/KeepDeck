// @vitest-environment happy-dom
import { act, createElement, lazy, Suspense } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { usageChartView } from "../../presentation/stats/usageChartView";
import { timelineOf } from "../../presentation/stats/usageQuestions";
import { overviewReply } from "../../presentation/stats/usageReply.testSupport";

/** The chart's module: how often it was asked for, and whether it comes. */
const chunk = vi.hoisted(() => ({ asked: 0, fails: false }));

beforeEach(() => {
  chunk.asked = 0;
  chunk.fails = false;
  vi.resetModules();
  vi.doMock("./UsageChart", () => {
    chunk.asked += 1;
    if (chunk.fails) throw new Error("the chunk did not load");
    return { UsageChart: () => createElement("i", { className: "chart" }) };
  });
  vi.useFakeTimers();
});

afterEach(() => vi.useRealTimers());

const open = async (load: typeof import("./usageChartChunk").loadUsageChart) => {
  const host = document.createElement("div");
  const root = createRoot(host);
  const Chart = lazy(load);
  await act(async () => {
    root.render(createElement(Suspense, { fallback: null }, createElement(Chart, { view: usageChartView(present(timelineOf(overviewReply()), "a timeline"), new Map(), null), onOpenDay: () => {} })));
    await vi.dynamicImportSettled();
  });
  const drawn = host.querySelector(".chart") !== null;
  act(() => root.unmount());
  return drawn;
};

it("is fetched once the app is quiet, and the tab opens on what was fetched", async () => {
  const { fetchUsageChartEarly, loadUsageChart } = await import("./usageChartChunk");
  fetchUsageChartEarly();
  await vi.advanceTimersByTimeAsync(500);
  expect(chunk.asked, "not while the app starts").toBe(0);
  await vi.advanceTimersByTimeAsync(5_000);
  await vi.dynamicImportSettled();
  expect(chunk.asked).toBe(1);
  expect(await open(loadUsageChart)).toBe(true);
  expect(chunk.asked, "one import for both").toBe(1);
});

it("says nothing of a fetch that failed, and the tab asks again", async () => {
  const unhandled = vi.fn();
  process.on("unhandledRejection", unhandled);
  try {
    const { fetchUsageChartEarly, loadUsageChart } = await import("./usageChartChunk");
    chunk.fails = true;
    fetchUsageChartEarly();
    await vi.advanceTimersByTimeAsync(5_000);
    await vi.dynamicImportSettled();
    expect(chunk.asked).toBe(1);
    vi.useRealTimers();
    // Node tells of a rejection nobody took once the task is over.
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(unhandled).not.toHaveBeenCalled();
    chunk.fails = false;
    expect(await open(loadUsageChart)).toBe(true);
  } finally {
    process.off("unhandledRejection", unhandled);
  }
});
