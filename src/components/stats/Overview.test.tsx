// @vitest-environment happy-dom
import { act, createElement, type ComponentProps } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { LimitsStanding } from "../../ipc/generated/limits/LimitsStanding";
import type { UsageReply } from "../../ipc/generated/usage/UsageReply";
import type { UsageStep } from "../../ipc/generated/usage/UsageStep";
import { agentGroup, overviewReply, sumOf, workspaceGroup, workspaceOf } from "../../presentation/stats/usageReply.testSupport";
import type { DeckWorkspace } from "../../presentation/stats/workspaceNames";
import { agentLimits, DAY, HOUR, LIMITS_NOW, limitsStanding } from "../../presentation/usage/limits.testSupport";
import { Overview } from "./Overview";

// The chart is loaded lazily and is recharts' business; a stand-in keeps the
// library out of this file and records what the tab handed it.
const chart = vi.hoisted(() => ({ title: null as string | null, draws: 0 }));
vi.mock("./UsageChart", () => ({
  UsageChart: ({ view }: { view: { title: string } }) => {
    chart.title = view.title;
    chart.draws += 1;
    return null;
  },
}));

/** The Overview body maps its views — overviewView, usageChartView and
 * limitsGlanceView, each tested on its own — so the cases here read the
 * markup the reader sees, over an answer stated in full. */
type Said = Parameters<typeof overviewReply>[0];

/** One of each for every render, as the dialog holds one. */
const COLORS: ReadonlyMap<string, string> = new Map();
const DECK: readonly DeckWorkspace[] = [];

const SPENT = sumOf({ input: 1_000, output: 100, cacheReads: 50_000 }, { costs: { input: 0.2, output: 0.05 } });
const STEPS: UsageStep[] = [{ day: "2026-12-22", hour: null, sum: SPENT, agents: [{ agent: "claude", amount: 1_100 }] }];

describe("Overview", () => {
  let root: Root;
  let host: HTMLElement;

  beforeEach(() => {
    document.body.innerHTML = "<div id='host'></div>";
    host = present(document.getElementById("host"), "the #host element");
    root = createRoot(host);
    chart.title = null;
    chart.draws = 0;
  });

  afterEach(() => act(() => root.unmount()));

  const render = (said: Said, over?: Parameters<typeof renderReply>[1]) => renderReply(overviewReply({ sum: SPENT, steps: STEPS, ...said }), over);

  const renderReply = async (
    reply: UsageReply,
    { limits = limitsStanding([]), onOpenLimits = () => {}, onOpenBreakdown = () => {} }: {
      limits?: LimitsStanding | null;
      onOpenLimits?: () => void;
      onOpenBreakdown?: ComponentProps<typeof Overview>["onOpenBreakdown"];
    } = {},
  ) => {
    await act(async () => {
      root.render(createElement(Overview, { reply, deck: DECK, colors: COLORS, agentIcons: new Map(), limits, onOpenLimits, onOpenBreakdown }));
    });
  };
  const figures = () => [...host.querySelectorAll(".stats__band .stats__figure")].map((figure) => figure.textContent);

  it("says an empty period in every place of its own, and goes on showing the limits", async () => {
    const limits = limitsStanding([agentLimits("codex", [{ usedPct: 37, resetsAt: LIMITS_NOW + 3 * HOUR }])]);
    const idle: Said = { sum: sumOf({}), comparison: { kind: "noUsage" }, answer: { used: false }, steps: [] };
    await render(idle, { limits });
    expect(host.querySelector(".stats__chart .stats__chart-empty")?.textContent).toBe("No usage in 7 days");
    expect(chart.title).toBeNull();
    expect([...host.querySelectorAll(".stats__top-empty")].map((note) => note.textContent)).toEqual(["No usage in 7 days", "No usage in 7 days"]);
    expect(figures()).toEqual(["Tokens0no usage in 7 days", "Input0", "Output0", "Cache writes0", "Cache reads0"]);
    expect(host.querySelector(".stats__change")).toBeNull();
    expect(host.querySelectorAll(".stats__figure-caption")).toHaveLength(1);
    expect(host.querySelector(".stats__glance-window")?.textContent).toContain("37%");

    // Usage with no known price: the card says so instead of empty bars.
    await render({ measure: "spend", sum: sumOf({ input: 9 }) });
    expect(host.querySelector(".stats__chart-empty")?.textContent).toBe("None of this usage has a known price.");
    expect(chart.title).toBeNull();
  });

  it("draws the chart again only when its timeline is new, and every other figure at once", async () => {
    const first = overviewReply({ sum: SPENT, steps: STEPS });
    await renderReply(first);
    expect(chart.draws).toBe(1);
    // The tab rendered again: another limits reading, the same usage.
    await renderReply(first, { limits: limitsStanding([], LIMITS_NOW, 2) });
    expect(chart.draws).toBe(1);
    // A later answer that keeps the timeline: another comparison, a price.
    const said = { sum: sumOf({ input: 1_000, output: 100, cacheReads: 50_000 }, { costs: { input: 7, output: 1 } }), comparison: { kind: "changed", by: 0.5 } } as const;
    const next = overviewReply({ ...said, steps: STEPS });
    const kept = first.answers.filter((answer) => answer.found.kind === "timeline");
    await renderReply({ ...next, answers: next.answers.map((answer) => (answer.found.kind === "timeline" ? (kept[0] ?? answer) : answer)) });
    expect(chart.draws).toBe(1);
    expect(figures().slice(0, 2)).toEqual(["Tokens1.1k↑ 50%vs the 7 days before", "Input1k≈$7.00"]);
    // Another timeline.
    await renderReply(overviewReply({ ...said, steps: STEPS, period: 30 }));
    expect(chart.draws).toBe(2);
  });

  it("is five figures in one row, all of it leading, in the measure of the answer", async () => {
    await render({ comparison: { kind: "changed", by: -0.2 }, measure: "spend" });
    expect(figures()).toEqual([
      "Spent≈$0.25↓ 20%vs the 7 days before",
      "Input≈$0.201k tokens",
      "Output≈$0.05100 tokens",
      "Cache writes≈$0.000 tokens",
      "Cache reads≈$0.0050k tokens",
    ]);
    expect(host.querySelectorAll(".stats__figure--hero")).toHaveLength(1);
    expect(host.querySelector(".stats__figure--hero .stats__change--good")?.textContent).toBe("↓ 20%");
    expect(chart.title).toBe("Spend per day");
  });

  it("names each agent's amount over the chart", async () => {
    await render({ groups: { agent: [agentGroup("codex", sumOf({ input: 700 })), agentGroup("claude", sumOf({ input: 400 }))] } });
    expect(chart.title).toBe("Tokens per day");
    expect(present(host.querySelector(".stats__legend"), "the legend").textContent).toBe("claude400codex700");
  });

  it("lists where and on what in one tile with the limits, each with its door", async () => {
    const [openLimits, openBreakdown] = [vi.fn(), vi.fn()];
    await render({ groups: { workspace: [workspaceGroup(workspaceOf("KeepDeck"), SPENT)] } }, { onOpenLimits: openLimits, onOpenBreakdown: openBreakdown });
    const lists = [...host.querySelectorAll(".stats__lists > .stats__top")];
    expect(lists.map((list) => list.querySelector("h3")?.textContent)).toEqual([
      "WorkspacesBreakdown →",
      "ModelsBreakdown →",
      "Limits nowLimits →",
    ]);
    expect(lists[0]?.querySelector(".stats__top-row")?.textContent).toBe("KeepDeckclosed1.1k");
    expect(lists[2]?.textContent).toContain("No provider reports yet.");
    act(() => present(lists[1]?.querySelector("button"), "the Models door").click());
    expect(openBreakdown).toHaveBeenCalledWith("model");
    act(() => present(lists[2]?.querySelector("button"), "the Limits door").click());
    expect(openLimits).toHaveBeenCalledOnce();
  });

  it("glances at a reported window with its percent and reset", async () => {
    await render({}, { limits: limitsStanding([agentLimits("codex", [{ usedPct: 37, resetsAt: LIMITS_NOW + 3 * HOUR }])]) });
    const glance = present(host.querySelector(".stats__glance-window"), "a window line");
    expect(glance.textContent).toContain("codex");
    expect(glance.textContent).toContain("37%");
    expect(glance.textContent).toContain("3h");
  });

  it("says an old report's age beside the provider's name, neither dimmed with a window that reset", async () => {
    const limits = limitsStanding([
      agentLimits("claude", [{ usedPct: 9, resetsAt: LIMITS_NOW + 5 * DAY, windowMinutes: 10_080 }]),
      agentLimits(
        "kimi",
        [
          // The first window has reset: its line dims, the name and the age in it must not.
          { usedPct: 3, resetsAt: LIMITS_NOW - HOUR, over: true },
          { usedPct: 1, resetsAt: LIMITS_NOW + HOUR, windowMinutes: 10_080 },
        ],
        { reportedAt: LIMITS_NOW - 4 * DAY, old: true },
      ),
    ]);
    await render({}, { limits });
    // The fuller claude comes first: the glance reads the Limits cards, riskiest first.
    const [claude, kimi] = [...host.querySelectorAll(".stats__glance-provider")];
    expect(claude?.querySelector(".stats__glance-agent")?.textContent).toBe("claude");
    const [first, second] = [...(kimi?.querySelectorAll(".stats__glance-window") ?? [])];
    expect(first?.classList.contains("stats__glance-window--expired")).toBe(true);
    const name = present(first?.querySelector(":scope > .stats__glance-agent"), "the name's cell");
    expect(name.querySelector(".stats__glance-name")?.getAttribute("title")).toBe("kimi");
    expect(name.querySelector(".stats__glance-age")?.textContent).toBe("4d ago");
    expect(kimi?.querySelectorAll(".stats__glance-age")).toHaveLength(1);
    expect(second?.querySelector(".stats__glance-agent")?.textContent).toBe("");
    // Each provider is named by its agent's mark — here the fallback prompt, no mark being known.
    expect(name.querySelector("svg")).not.toBeNull();
  });

  it("says that the limits are being read before any are known", async () => {
    await render({}, { limits: null });
    const glance = [...host.querySelectorAll(".stats__top")][2];
    expect(glance?.textContent).toContain("Loading limits…");
    expect(glance?.textContent).not.toContain("No provider reports yet.");
  });

  it("says what the money is and what it is missing", async () => {
    await render({ measure: "spend", sum: sumOf({ input: 4_000 }, { costs: { input: 0.25 }, unpriced: { input: 3_000 } }) });
    expect(present(host.querySelector(".stats__coverage"), "the note").textContent).toContain("a sum marked “+” leaves them out");
    expect(host.querySelector(".stats__figure-value")?.textContent).toBe("≈$0.25+");
  });
});
