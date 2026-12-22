import { describe, expect, it } from "vitest";
import { formatMoment } from "../format";
import type { AgentLimits } from "../../ipc/generated/limits/AgentLimits";
import type { WindowStanding } from "../../ipc/generated/limits/WindowStanding";
import { agentLimits, DAY, extraUsage, HOUR, LIMITS_NOW as NOW, limitsStanding, MINUTE } from "../usage/limits.testSupport";
import { accountLimitsView } from "./providersView";
import { replyOf, windowAnswer } from "./usageReply.testSupport";

const COLORS = new Map([["claude", "#c1"]]);
const REPORTED = { reportedAt: NOW - MINUTE };

const fiveH = (over: Partial<WindowStanding> = {}): Partial<WindowStanding> => ({ usedPct: 10, resetsAt: NOW + HOUR, windowMinutes: 300, ...over });
/** A week window with six days of it gone. */
const week = (over: Partial<WindowStanding> = {}): Partial<WindowStanding> => ({ usedPct: 10, resetsAt: NOW + DAY, windowMinutes: 10_080, ...over });
const month = (over: Partial<WindowStanding> = {}): Partial<WindowStanding> => ({ usedPct: 99, resetsAt: NOW + 20 * DAY, windowMinutes: 43_200, ...over });
const over = fiveH({ usedPct: 40, resetsAt: NOW - HOUR, over: true });
const out = (inMs: number, urgency: "tooClose" | "warn" | "critical") => ({ forecast: { kind: "out", outAt: NOW + inMs, urgency } }) as const;

const viewOf = (...agents: AgentLimits[]) => accountLimitsView({ limits: limitsStanding(agents), reply: null, colors: COLORS });
function cardsOf(...agents: AgentLimits[]) {
  const view = viewOf(...agents);
  if (view.kind !== "cards") throw new Error(`no cards, but ${view.kind}`);
  return view.cards;
}
function cardOf(windows: Partial<WindowStanding>[], account: Parameters<typeof agentLimits>[2] = REPORTED) {
  const [card] = cardsOf(agentLimits("claude", windows, account));
  if (card === undefined) throw new Error("no card");
  return card;
}

describe("the Limits tab", () => {
  it("says the limits are being read, then how the tab fills before any CLI reports", () => {
    expect(accountLimitsView({ limits: null, reply: null, colors: COLORS })).toEqual({ kind: "loading", text: "Loading limits…" });
    expect(viewOf()).toEqual({
      kind: "empty",
      text: "No provider reports yet. Windows appear once a CLI reports its account limits.",
    });
  });

  it("says once per card how long ago the account reported, amber once the report is old", () => {
    const fresh = cardOf([fiveH()]);
    expect([fresh.updated, fresh.age]).toEqual([{ text: "Updated 1m ago" }, { text: "1m ago" }]);
    const old = cardOf([fiveH()], { reportedAt: NOW - 2 * HOUR, old: true });
    expect([old.updated, old.age]).toEqual([
      { text: "Updated 2h ago", className: "usage-level--warn" },
      { text: "2h ago", className: "usage-level--warn" },
    ]);
  });

  it("says how old a window is when it is older than its card says, and only then", () => {
    // A fresh card whose month a partial report left standing for two hours.
    const card = cardOf([week(), month({ readAt: NOW - 2 * HOUR, old: true })]);
    expect(card.updated).toEqual({ text: "Updated 1m ago" });
    expect(card.windows.map((window) => [window.label, window.age])).toEqual([
      ["week", null],
      ["month", { text: "Updated 2h ago", className: "usage-level--warn" }],
    ]);
    // A few minutes behind its card is not yet worth saying.
    const recent = cardOf([week(), month({ readAt: NOW - 5 * MINUTE })]);
    expect(recent.windows.every((window) => window.age === null)).toBe(true);
  });

  it("says a card's Extra Usage when its account has some, and only then", () => {
    const spending = extraUsage({ usedThisMonth: 5, monthlyCap: null });
    expect(cardOf([week()], { extraUsage: spending }).extraUsage).toMatchObject({ label: "Extra Usage", used: "$5.00" });
    expect(cardOf([week()]).extraUsage).toBeNull();
    // Extra Usage alone is a card of its own, not the empty state.
    expect(cardOf([], { extraUsage: spending })).toMatchObject({ windows: [], charted: [], others: [], extraUsage: { used: "$5.00" } });
  });

  it("says where a window's use went, on the window's own tile", () => {
    const card = cardOf([week(), month({ parts: [{ name: "code", usedPct: 25 }] })]);
    expect(card.windows.map((window) => window.parts)).toEqual([null, "code 25%"]);
  });

  it("gives each live window its own chart, the fullest on top while none warns", () => {
    const card = cardOf([fiveH({ usedPct: 30 }), week()]);
    expect(card.windows.map((window) => window.label)).toEqual(["5h", "week"]);
    expect(card.charted.map((entry) => [entry.window.label, entry.chart.ticks.length > 0])).toEqual([["5h", true], ["week", true]]);
    expect(card.others).toEqual([]);
    expect(card.color).toBe("#c1");
  });

  it("has nothing to chart of a window that is over — a small tile only", () => {
    const card = cardOf([over]);
    expect(card.charted).toEqual([]);
    expect(card.others).toEqual(card.windows);
  });

  it("says when a window resets and its forecast on lines of their own; one that is over waits for its next report", () => {
    const [live, gone] = cardOf([fiveH(), { ...over, ordinal: 1 }]).windows;
    expect(live).toMatchObject({
      reset: `resets in 1h 0m · ${formatMoment(NOW + HOUR, NOW)}`,
      verdict: { text: "No forecast yet — too few recent reports" },
    });
    expect(gone).toMatchObject({ reset: "reset — waiting for its next report", verdict: null, window: { over: true } });
    expect(gone?.id).not.toBe(live?.id);
  });

  it("colours a window's percentage near the limit, never of one that is over", () => {
    const windows = cardOf([week({ usedPct: 85 }), { ...over, usedPct: 85 }]).windows;
    expect(windows.map((window) => [window.window.over, window.percent.className])).toEqual([
      [true, undefined],
      [false, "usage-level--critical"],
    ]);
  });

  it("charts one model's week on its clock too, without this machine's usage", () => {
    const view = accountLimitsView({
      limits: limitsStanding([agentLimits("claude", [fiveH(), week({ usedPct: 40, scope: "opus" })])]),
      reply: replyOf([
        windowAnswer({ agent: "claude", from: NOW - 4 * HOUR, to: NOW + HOUR }, [[NOW - HOUR, NOW, 2, 0]]),
        windowAnswer({ agent: "claude", from: NOW - 6 * DAY, to: NOW + DAY }, [[NOW - DAY, NOW, 2, 0]]),
      ]),
      colors: COLORS,
    });
    const charted = view.kind === "cards" ? view.cards[0]?.charted : undefined;
    expect(charted?.map((entry) => [entry.window.label, entry.chart.usage.length > 0])).toEqual([["week", false], ["5h", true]]);
  });

  it("tells two weeks of one provider apart, on the tile and in the chart's name", () => {
    const card = cardOf([week({ usedPct: 40 }), week({ usedPct: 20, scope: "opus" })]);
    expect(card.windows.map((window) => window.label)).toEqual(["week", "week · opus"]);
    expect(card.charted.map((entry) => entry.chart.summary)).toEqual([
      expect.stringMatching(/^claude week: 40% used/),
      expect.stringMatching(/^claude week · opus: 20% used/),
    ]);
  });

  it("puts the most urgent provider first: severity, then how soon, then how full", () => {
    const cards = cardsOf(
      agentLimits("calm", [fiveH({ usedPct: 95, forecast: { kind: "idle" } })]),
      agentLimits("full", [fiveH({ usedPct: 90, ...out(50 * MINUTE, "warn") })]),
      agentLimits("saved", [fiveH({ usedPct: 97, ...out(MINUTE, "tooClose") })]),
      agentLimits("sooner", [fiveH({ usedPct: 20, ...out(40 * MINUTE, "warn") })]),
      agentLimits("urgent", [fiveH({ usedPct: 30, ...out(45 * MINUTE, "critical") })]),
    );
    expect(cards.map((card) => card.agent)).toEqual(["urgent", "sooner", "full", "saved", "calm"]);
  });

  it("puts a warning window above a fuller calm one inside a card", () => {
    const card = cardOf([fiveH({ usedPct: 20, ...out(30 * MINUTE, "warn") }), week({ usedPct: 60, forecast: { kind: "idle" } })]);
    expect(card.charted.map((entry) => entry.window.label)).toEqual(["5h", "week"]);
    // Without the warning the fuller week leads.
    expect(cardOf([fiveH({ usedPct: 20 }), week({ usedPct: 60 })]).charted.map((entry) => entry.window.label)).toEqual(["week", "5h"]);
  });
});
