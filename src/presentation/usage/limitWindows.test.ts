import { describe, expect, it } from "vitest";
import { agentLimits, LIMITS_NOW, limitsStanding, windowStanding } from "./limits.testSupport";
import {
  chipWindows,
  limitLevel,
  panelWindows,
  reportedAgents,
  tightestWindow,
  urgencyLevel,
  windowKey,
  windowLabel,
  windowLevel,
  windowNames,
  type WindowName,
} from "./limitWindows";

const FIVE_H = windowStanding({ usedPct: 10, windowMinutes: 300 });
const WEEKLY = windowStanding({ usedPct: 20, windowMinutes: 10_080 });
const PLAN = windowStanding({ usedPct: 30, windowMinutes: null });
const QUOTA = windowStanding({ usedPct: 40, windowMinutes: null, scope: "quota" });

describe("reportedAgents", () => {
  it("passes over accounts billed by use, and knows none before the limits are read", () => {
    const claude = agentLimits("claude", [{}]);
    const billed = { agent: "opencode", reportedAt: LIMITS_NOW, old: false, account: { kind: "unavailable" as const } };
    expect(reportedAgents(limitsStanding([billed, claude]))).toEqual([claude]);
    expect(reportedAgents(null)).toEqual([]);
  });
});

describe("chipWindows / panelWindows", () => {
  it("gives the chip up to two of the account's own windows, shortest first", () => {
    expect(chipWindows([QUOTA, PLAN, WEEKLY, FIVE_H])).toEqual([FIVE_H, WEEKLY]);
    expect(chipWindows([PLAN])).toEqual([PLAN]);
  });

  it("gives the panel everything, windows of one model or bucket last", () => {
    expect(panelWindows([QUOTA, WEEKLY, FIVE_H])).toEqual([FIVE_H, WEEKLY, QUOTA]);
  });

  it("keeps windows without a length in the order they were told", () => {
    const other = windowStanding({ usedPct: 71, windowMinutes: null, ordinal: 1 });
    expect(panelWindows([PLAN, other, FIVE_H])).toEqual([FIVE_H, PLAN, other]);
  });
});

describe("tightestWindow", () => {
  it("picks the chip window closest to its limit, never one of a single model", () => {
    expect(tightestWindow([FIVE_H, WEEKLY, QUOTA])).toBe(WEEKLY);
    const fuller = { ...FIVE_H, usedPct: 70 };
    expect(tightestWindow([fuller, WEEKLY])).toBe(fuller);
  });

  it("keeps the shorter window on a tie, and has nothing to say without one", () => {
    expect(tightestWindow([FIVE_H, { ...WEEKLY, usedPct: 10 }])).toBe(FIVE_H);
    expect(tightestWindow([])).toBeNull();
  });

  it("ranks only the live windows: one that is over is history, not a limit", () => {
    const over = { ...FIVE_H, usedPct: 97, over: true };
    const live = { ...WEEKLY, usedPct: 85 };
    expect(tightestWindow([over, live])).toBe(live);
    expect(tightestWindow([{ ...over, over: false }, live])?.usedPct).toBe(97);
    // Every window over: the last readings are all there is to show.
    expect(tightestWindow([over, { ...live, over: true }])).toBe(over);
  });
});

describe("levels", () => {
  it("goes amber at 60 and red at 80", () => {
    expect([59.9, 60, 79.9, 80].map(limitLevel)).toEqual([null, "warn", "warn", "critical"]);
  });

  it("never colours a window that is over: its percentage is of the one before", () => {
    expect(windowLevel({ usedPct: 90, over: false })).toBe("critical");
    expect(windowLevel({ usedPct: 90, over: true })).toBeNull();
  });

  it("leaves a run-out too close to the reset calm", () => {
    expect((["tooClose", "warn", "critical"] as const).map(urgencyLevel)).toEqual([null, "warn", "critical"]);
  });
});

describe("windowLabel", () => {
  it("names a window by its length, else by its scope, else as the plan's", () => {
    const label = (windowMinutes: number | null, scope?: string) => {
      const window = { windowMinutes, ...(scope === undefined ? {} : { scope }) };
      return [windowLabel(window), windowLabel(window, "long")];
    };
    expect(label(300)).toEqual(["5h", "5h"]);
    expect(label(1_440)).toEqual(["day", "day"]);
    expect(label(10_080)).toEqual(["wk", "week"]);
    expect(label(43_200)).toEqual(["mo", "month"]);
    expect(label(null, "seven_day_fable")).toEqual(["seven_day_fable", "seven_day_fable"]);
    expect(label(null)).toEqual(["plan", "plan"]);
  });
});

describe("windowKey", () => {
  it("tells apart windows that share a length, and stays with a window as it fills", () => {
    const names = [
      WEEKLY,
      { ...WEEKLY, agent: "codex" },
      { ...WEEKLY, scope: "opus" },
      { ...WEEKLY, meter: "codex" },
      { ...WEEKLY, ordinal: 1 },
      FIVE_H,
    ];
    expect(new Set(names.map(windowKey)).size).toBe(names.length);
    const fuller = { ...WEEKLY, usedPct: 99, over: true };
    expect(windowKey(fuller)).toBe(windowKey(WEEKLY));
  });
});

describe("windowNames", () => {
  const named = (all: WindowName[], form: "short" | "long" = "long") => all.map((window) => windowNames(all)(window, form));
  const week = (over: Partial<WindowName> = {}): WindowName => ({ agent: "codex", windowMinutes: 10_080, ...over });

  it("leaves names that read differently as they are, and never compares two agents", () => {
    expect(named([FIVE_H, WEEKLY, PLAN, QUOTA])).toEqual(["5h", "week", "plan", "quota"]);
    expect(named([week(), week({ agent: "claude" })])).toEqual(["week", "week"]);
  });

  it("says the scope of one that would read as another, and numbers neither", () => {
    expect(named([week(), week({ scope: "opus" })])).toEqual(["week", "week · opus"]);
    // Alone, a scoped week is just the week.
    expect(named([week({ scope: "opus" })])).toEqual(["week"]);
  });

  it("numbers those still alike by meter, then by place, whatever order they come in", () => {
    const [none, second, primary, secondary] = [week(), week({ ordinal: 1 }), week({ meter: "primary" }), week({ meter: "secondary" })];
    const numbers = (all: WindowName[]) => [none, second, primary, secondary].map((window) => windowNames(all)(window, "long"));
    expect(numbers([none, second, primary, secondary])).toEqual(["week 1", "week 2", "week 3", "week 4"]);
    expect(numbers([secondary, second, none, primary])).toEqual(["week 1", "week 2", "week 3", "week 4"]);
    expect(windowNames([none, second])(second)).toBe("wk 2");
  });

  it("numbers two of one scope after it, and never says a scope twice", () => {
    expect(named([week(), week({ scope: "opus" }), week({ scope: "opus", ordinal: 1 })])).toEqual(["week", "week · opus 1", "week · opus 2"]);
    // A length without a word of its own is named by the scope already.
    const opus = (days: number) => ({ agent: "claude", windowMinutes: days * 1_440, scope: "Opus" });
    expect(named([opus(3), opus(14)])).toEqual(["Opus 1", "Opus 2"]);
  });

  it("numbers plan windows by their length, none last, in any order given", () => {
    const [short, long, none] = [week({ windowMinutes: 3 * 1_440 }), week({ windowMinutes: 14 * 1_440 }), week({ windowMinutes: null })];
    expect(named([short, long, none])).toEqual(["plan 1", "plan 2", "plan 3"]);
    expect(named([none, long, short])).toEqual(["plan 3", "plan 2", "plan 1"]);
  });
});
