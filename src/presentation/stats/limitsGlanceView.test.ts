import { describe, expect, it } from "vitest";
import { HOUR, LIMITS_NOW as NOW, MINUTE, windowStanding } from "../usage/limits.testSupport";
import type { ProviderCardView, ProviderWindowView } from "./providersView";
import { limitsGlanceView } from "./limitsGlanceView";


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

  it("says a reading is old only when it is old enough to doubt — as its age, under the provider's name", () => {
    const glance = (over: Partial<ProviderCardView>) => {
      const [provider] = limitsGlanceView({ kind: "cards", title: "", cards: [card(over)] }, NOW).providers;
      return { line: provider?.age, cells: provider?.windows.map((w) => w.age) };
    };
    const old = { updated: { text: "Updated 3h ago", className: "usage-level--warn" }, age: { text: "3h ago", className: "usage-level--warn" } };
    expect(glance({})).toEqual({ line: null, cells: [null] });
    // One window: the age takes a short line of its own under the name.
    expect(glance(old)).toEqual({ line: old.age, cells: [null] });
    // More windows: it fills the empty name cell of the second line, once.
    const three = [windowView({ id: "a" }), windowView({ id: "b" }), windowView({ id: "c" })];
    expect(glance({ ...old, windows: three })).toEqual({ line: null, cells: [null, old.age, null] });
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
