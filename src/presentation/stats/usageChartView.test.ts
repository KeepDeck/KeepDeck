import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { UsageHour } from "../../ipc/generated/usage/UsageHour";
import type { UsageMeasure } from "../../ipc/generated/usage/UsageMeasure";
import type { UsageStep } from "../../ipc/generated/usage/UsageStep";
import type { UsageSum } from "../../ipc/generated/usage/UsageSum";
import type { StatsPeriod } from "./statsPeriods";
import { barStep, stepValue, usageChartView, usageTipView } from "./usageChartView";
import { timelineOf } from "./usageQuestions";
import { overviewReply, sumOf } from "./usageReply.testSupport";

const COLORS = new Map([["claude", "#111111"]]);

const SINCE = "2026-02-02";

const step = (day: string, agents: Record<string, number | null> = {}, sum: UsageSum = sumOf({ input: 1 }), hour: UsageHour | null = null): UsageStep => ({
  day, hour, sum, agents: Object.entries(agents).map(([agent, amount]) => ({ agent, amount })),
});
const chart = (steps: UsageStep[], measure: UsageMeasure = "tokens", period: StatsPeriod = 7) =>
  usageChartView(present(timelineOf(overviewReply({ steps, measure, period })), "a timeline"), COLORS, SINCE);
const tip = (one: UsageStep, measure: UsageMeasure = "tokens") => {
  const view = chart([one], measure);
  return usageTipView(view, true, view.steps[0]?.key);
};

describe("the usage chart", () => {
  it("is titled by its measure and step, and labels its values in the measure", () => {
    expect([chart([]).title, chart([], "spend").title, chart([], "tokens", 1).title, chart([], "spend", 1).title]).toEqual([
      "Tokens per day", "Spend per day", "Tokens per hour", "Spend per hour",
    ]);
    expect([chart([]).axis(1_500_000), chart([], "spend").axis(1_500)]).toEqual(["1.5M", "$1,500"]);
  });

  it("stacks the agents that have an amount in a fixed alphabetical order", () => {
    const view = chart([step("2026-12-21", { zeta: null, codex: 1 }), step("2026-12-22", { claude: 2, codex: 3 })], "spend");
    expect(view.agents).toEqual(["claude", "codex"]);
    expect([view.color("claude"), view.color("codex")]).toEqual(["#111111", "#596273"]);
    expect(view.steps.map((one) => [stepValue(one, "claude"), stepValue(one, "codex"), stepValue(one, "zeta")])).toEqual([[0, 1, 0], [2, 3, 0]]);
  });

  it("labels a step by its own date or hour, wherever the page thinks it is", () => {
    const days = chart([step("2026-12-08")]);
    expect(days.steps.map(({ key }) => days.tick(key))).toEqual(["Dec 8"]);
    const hours = chart([step("2026-12-22", {}, undefined, { hour: 0, again: false }), step("2026-12-22", {}, undefined, { hour: 14, again: false })], "tokens", 1);
    expect(hours.steps.map(({ key }) => hours.tick(key))).toEqual(["00:00", "14:00"]);
  });

  it("keeps an hour the clock showed twice as two steps of one label", () => {
    const twice = [false, true].map((again, at) => step("2026-10-25", { claude: at + 1 }, undefined, { hour: 2, again }));
    const view = chart(twice, "tokens", 1);
    expect(new Set(view.steps.map(({ key }) => key)).size).toBe(2);
    expect(view.steps.map(({ key }) => view.tick(key))).toEqual(["02:00", "02:00"]);
    expect(view.steps.map(({ key }) => usageTipView(view, true, key)?.heading)).toEqual(["Oct 25, 02:00", "Oct 25, 02:00 again"]);
    expect(view.steps.map(({ key }) => usageTipView(view, true, key)?.rows[0]?.amount)).toEqual(["1", "2"]);
  });
});

describe("a bar that opens its day", () => {
  it("is a day's, called by its date and what was used, and not one before the first record", () => {
    const view = chart([step("2026-02-01"), step(SINCE, {}, sumOf({})), step("2026-12-16", {}, sumOf({ input: 1_500 }))]);
    expect(view.steps.map(({ door }) => door)).toEqual([null, "Mon, Feb 2, 2026: 0", "Wed, Dec 16, 2026: 1.5k"]);
    const nothing = usageChartView(present(timelineOf(overviewReply({ steps: [step("2026-12-16")] })), "a timeline"), COLORS, null);
    expect(nothing.steps.map(({ door }) => door)).toEqual([null]);
  });

  it("is never an hour's", () => {
    expect(chart([step("2026-12-22", {}, undefined, { hour: 9, again: false })], "tokens", 1).steps.map(({ door }) => door)).toEqual([null]);
  });

  it("is reached by the arrows and the ends of the row, and no further", () => {
    expect(["ArrowLeft", "ArrowRight", "Home", "End", "x"].map((key) => barStep(key, 3, 7))).toEqual([2, 4, 0, 6, null]);
    expect([barStep("ArrowLeft", 0, 7), barStep("ArrowRight", 6, 7)]).toEqual([0, 6]);
  });
});

describe("the chart's hover card", () => {
  it("names the agents' amounts and, apart from them, what was read back from the cache", () => {
    const sum = sumOf({ input: 1_800, cacheReads: 3_700_000_000 }, { costs: { input: 2, cacheReads: 612 } });
    expect(tip(step("2026-12-22", { claude: 1_500, kimi: 300 }, sum))).toEqual({
      heading: "Tue, Dec 22, 2026",
      rows: [{ agent: "claude", color: "#111111", amount: "1.5k" }, { agent: "kimi", color: "#596273", amount: "300" }],
      unpriced: null,
      cacheReads: { label: "Cache reads", amount: "3.7B" },
    });
    expect(tip(step("2026-12-22", { claude: 614 }, sum), "spend")).toMatchObject({
      rows: [{ agent: "claude", amount: "≈$614.00" }],
      cacheReads: { label: "of it cache reads", amount: "≈$612.00" },
    });
  });

  it("says zero tokens of a day of nothing but cache reads", () => {
    expect(tip(step("2026-12-22", { claude: 0 }, sumOf({ cacheReads: 7_000 })))).toMatchObject({
      rows: [{ agent: "claude", amount: "0 tokens" }],
      cacheReads: { label: "Cache reads", amount: "7k" },
    });
  });

  it("says in money what no price covers, and no cost of reads that have none", () => {
    expect(tip(step("2026-12-22", { claude: null }, sumOf({ input: 10, cacheReads: 5 })), "spend")).toMatchObject({
      rows: [], unpriced: "15 tokens without a known price", cacheReads: null,
    });
    expect(tip(step("2026-12-22", { claude: 10 }, sumOf({ input: 10 })))).toMatchObject({ unpriced: null, cacheReads: null });
  });

  it("stays shut while nothing is hovered or nobody used the step", () => {
    const view = chart([step("2026-12-21", {}, sumOf({})), step("2026-12-22", { claude: 1 })]);
    expect(usageTipView(view, false, view.steps[1]?.key)).toBeNull();
    expect(usageTipView(view, true, view.steps[0]?.key)).toBeNull();
    expect(usageTipView(view, true, "elsewhere")).toBeNull();
    expect(usageTipView(view, true, view.steps[1]?.key)).not.toBeNull();
  });
});
