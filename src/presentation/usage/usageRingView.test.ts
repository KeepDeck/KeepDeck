import { describe, expect, it } from "vitest";
import type { AgentInfo } from "../../domain/agents";
import type { WindowStanding } from "../../ipc/generated/limits/WindowStanding";
import { agentLimits, DAY, HOUR, LIMITS_NOW as NOW } from "./limits.testSupport";
import { usagePanelView } from "./usagePanelView";
import { usageRingView } from "./usageRingView";

const FIVE_H = { resetsAt: NOW + HOUR, windowMinutes: 300 };
const WEEK = { resetsAt: NOW + 90 * HOUR, windowMinutes: 10_080 };
const MONTH = { resetsAt: NOW + 20 * DAY, windowMinutes: 43_200 };
const reported = (...windows: Partial<WindowStanding>[]) => agentLimits("claude", windows);
const account = (five: number, week: number) => reported({ ...FIVE_H, usedPct: five }, { ...WEEK, usedPct: week });

const CLAUDE: AgentInfo = { id: "claude", label: "Claude", command: "claude", features: [], installed: true, path: null };

describe("usageRingView", () => {
  it("fills the ring to the tightest window and names every window in the hover", () => {
    const view = usageRingView("Claude Code", account(38, 61), NOW, "used");
    expect(view.fill).toBe(61);
    expect(view.value).toEqual({ text: "61%", className: "usage-level--warn" });
    expect(view.level).toBe("warn");
    expect(view.title).toBe("Claude Code · 5h 38% · wk 61%");
  });

  it("stays calm below the thresholds", () => {
    expect(usageRingView("Codex", account(9, 29), NOW, "used").level).toBeNull();
  });

  it("waits, empty, until the first report", () => {
    const view = usageRingView("Kimi", undefined, NOW, "used");
    expect(view).toMatchObject({ fill: 0, value: null, level: null, stale: false });
    expect(view.title).toBe("Kimi: waiting for the first report");
  });

  it("says when the numbers are old, and follows the display setting", () => {
    const windows = [{ ...FIVE_H, usedPct: 9 }, { ...WEEK, usedPct: 29 }];
    const old = usageRingView("Codex", agentLimits("codex", windows, { reportedAt: NOW - 3 * HOUR, old: true }), NOW, "left");
    expect(old.stale).toBe(true);
    expect(old.title).toContain("showing data from 3h ago");
    expect(old.title).toContain("wk 71% left");
  });

  it("is as old as the reading it shows, though its account reported since", () => {
    // A fresh week beside a month a partial report left standing for hours:
    // the ring shows the month, so it says how old the month is.
    const mixed = reported({ ...WEEK, usedPct: 43 }, { ...MONTH, usedPct: 99, readAt: NOW - 3 * HOUR, old: true });
    const view = usageRingView("Codex", mixed, NOW, "used");
    expect(view.fill).toBe(99);
    expect(view.stale).toBe(true);
    expect(view.title).toContain("showing data from 3h ago");
  });

  it("goes critical at the red threshold and never fills past the ring", () => {
    const over = usageRingView("Claude Code", account(12, 130), NOW, "used");
    expect(over.fill).toBe(100);
    expect(over.level).toBe("critical");
  });

  it("shows the live window when the tighter one has already reset", () => {
    const reset = reported({ ...FIVE_H, usedPct: 97, resetsAt: NOW - 1_000, over: true }, { ...WEEK, usedPct: 85 });
    const view = usageRingView("Claude Code", reset, NOW, "used");
    expect(view.value?.text).toBe("85%");
    expect(view.fill).toBe(85);
    expect(view.level).toBe("critical");
  });

  it("calls a window what the panel calls it, though it shows only two of three alike", () => {
    // By the order of their names the chip's first two are the second and third.
    const weeks = reported({ ...WEEK, usedPct: 10, meter: "b" }, { ...WEEK, usedPct: 20, meter: "c" }, { ...WEEK, usedPct: 30, meter: "a" });
    const chip = { agent: CLAUDE, limits: weeks };
    expect(usageRingView("Claude", weeks, NOW, "used").title).toBe("Claude · wk 2 10% · wk 3 20%");
    expect(usagePanelView(chip, NOW, "used").windows.map((window) => [window.label, window.value.text])).toEqual([
      ["week 2", "10%"], ["week 3", "20%"], ["week 1", "30%"],
    ]);
  });

  it("is an empty ring for an account that reported no windows", () => {
    expect(usageRingView("Codex", reported(), NOW, "used")).toMatchObject({ fill: 0, value: null, level: null });
  });
});
