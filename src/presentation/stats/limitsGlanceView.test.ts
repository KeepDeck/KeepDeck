import { describe, expect, it } from "vitest";
import { agentLimits, HOUR, LIMITS_NOW as NOW, limitsStanding, MINUTE, windowStanding } from "../usage/limits.testSupport";
import type { ProviderCardView, ProviderWindowView } from "./providersView";
import { limitsGlanceView, limitsNowView } from "./limitsGlanceView";

const windowView = (over: Partial<ProviderWindowView> = {}): ProviderWindowView => ({
  id: "w",
  label: "5h",
  percent: { text: "12% used" },
  window: windowStanding({ usedPct: 12, resetsAt: NOW + 2 * HOUR + 30 * MINUTE }),
  reset: "resets in 2h 30m",
  age: null,
  parts: null,
  verdict: null,
  ...over,
});
const card = (over: Partial<ProviderCardView> = {}): ProviderCardView => ({
  agent: "codex",
  color: "#d95926",
  updated: { text: "Updated 2m ago" },
  age: { text: "2m ago" },
  windows: [windowView()],
  charted: [],
  others: [],
  extraUsage: null,
  ...over,
});

describe("the limits glance", () => {
  it("is one line per window: bar, percent and the time to reset, the provider named once", () => {
    const view = limitsGlanceView(
      { kind: "cards", title: "Providers", cards: [card({ windows: [windowView({ id: "a" }), windowView({ id: "b", label: "week" })] })] },
      NOW,
    );
    expect(view.empty).toBeNull();
    expect(view.providers[0]?.windows.map((w) => [w.agent, w.label, w.percent.text, w.reset])).toEqual([
      ["codex", "5h", "12% used", "2h 30m"],
      [null, "week", "12% used", "2h 30m"],
    ]);
  });

  it("speaks a forecast only when it warns", () => {
    const calm = windowView({ verdict: { text: "Won't hit the limit · ~74% left" } });
    const warning = windowView({ verdict: { text: "Will hit the limit in ~40m", className: "usage-level--critical" } });
    const [provider] = limitsGlanceView({ kind: "cards", title: "", cards: [card({ windows: [calm, warning] })] }, NOW).providers;
    expect(provider?.windows.map((w) => w.alarm)).toEqual([
      null,
      { text: "Will hit the limit in ~40m", className: "usage-level--critical" },
    ]);
  });

  it("says a report is old only when it is old enough to doubt — once, of the provider", () => {
    const age = (over: Partial<ProviderCardView>) => limitsGlanceView({ kind: "cards", title: "", cards: [card(over)] }, NOW).providers[0]?.age;
    const old = { age: { text: "3h ago", className: "usage-level--warn" } };
    expect(age({})).toBeNull();
    expect(age(old)).toEqual(old.age);
    expect(age({ ...old, windows: [windowView({ id: "a" }), windowView({ id: "b" })] })).toEqual(old.age);
  });

  it("shows every window of every provider as the limits are told, and needs no usage for it", () => {
    const names = ["a", "b", "c", "d", "e", "f", "g"];
    const standing = limitsStanding(names.map((agent) => agentLimits(agent, [{ usedPct: 10, resetsAt: NOW + HOUR }, { usedPct: 20, resetsAt: NOW + 24 * HOUR, windowMinutes: 10_080 }])));
    const { providers } = limitsNowView(standing);
    expect(providers.map((provider) => provider.windows.length)).toEqual(names.map(() => 2));
    expect(providers[0]?.windows[0]?.reset).toBe("1h 0m");
    expect(limitsNowView(null)).toMatchObject({ providers: [], empty: "Loading limits…" });
  });

  it("marks a window that is over, and says so when no provider has reported", () => {
    const reset = windowView({ window: windowStanding({ usedPct: 80, resetsAt: NOW - HOUR, over: true }) });
    expect(limitsGlanceView({ kind: "cards", title: "", cards: [card({ windows: [reset] })] }, NOW).providers[0]?.windows[0]?.reset).toBe("reset");
    expect(limitsGlanceView({ kind: "empty", text: "x" }, NOW)).toEqual({
      title: "Limits now",
      link: "Limits →",
      providers: [],
      empty: "No provider reports yet.",
    });
  });

  it("does not say that nobody reported while the limits are being read", () => {
    expect(limitsGlanceView({ kind: "loading", text: "Loading limits…" }, NOW)).toMatchObject({ providers: [], empty: "Loading limits…" });
  });

  it("glances at windows only: a card of Extra Usage alone adds no provider", () => {
    const wallet = card({ agent: "kimi", windows: [], extraUsage: { label: "Extra Usage", used: "$5.00", bar: null, lines: [] } });
    expect(limitsGlanceView({ kind: "cards", title: "", cards: [wallet] }, NOW)).toMatchObject({ providers: [], empty: "No provider reports yet." });
    expect(limitsGlanceView({ kind: "cards", title: "", cards: [card(), wallet] }, NOW).providers.map((provider) => provider.agent)).toEqual(["codex"]);
  });
});
