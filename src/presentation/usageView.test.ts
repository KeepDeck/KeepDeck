import { describe, expect, it } from "vitest";
import { panelWindowLines, type WindowForecast } from "../domain/usage/windowForecast";
import { formatAge } from "../domain/usage";
import { panelWindowCaptions, reportedAgeCaption, usageLevelClass } from "./usageView";

describe("usageLevelClass", () => {
  it("colours a reading near a limit, and leaves a calm one alone", () => {
    expect(usageLevelClass("warn")).toBe("usage-level--warn");
    expect(usageLevelClass("critical")).toBe("usage-level--critical");
    expect(usageLevelClass(null)).toBeUndefined();
    expect(usageLevelClass(undefined)).toBeUndefined();
  });
});

describe("reportedAgeCaption", () => {
  it("says how long ago the account last reported", () => {
    const now = 1_800_000_000_000;
    const at = now - 5 * 60_000;
    expect(reportedAgeCaption(at, now)).toBe(`Updated ${formatAge(at, now)}`);
  });
});

describe("panelWindowCaptions", () => {
  const NOW = 1_800_000_000_000;
  const HOUR = 3_600_000;
  const window = { usedPct: 40, resetsAt: NOW + 2 * HOUR, windowMinutes: 300 };

  it("says the run-out, the reset, then how old an old reading is — in that order", () => {
    const out: WindowForecast = { kind: "out", outAt: NOW + HOUR, level: "critical" };
    const old = { ...window, readAt: NOW - 2 * HOUR };
    expect(panelWindowCaptions({ reportedAt: NOW }, old, out, NOW)).toEqual([
      { text: panelWindowLines(old, out, NOW)[0]?.text, className: "usage-level--critical" },
      { text: panelWindowLines(old, out, NOW)[1]?.text },
      { text: "Updated 2h ago", className: "usage-level--warn" },
    ]);
  });

  it("says only the reset of a window as fresh as its account", () => {
    expect(panelWindowCaptions({ reportedAt: NOW }, window, { kind: "unknown" }, NOW)).toEqual([
      { text: panelWindowLines(window, { kind: "unknown" }, NOW)[0]?.text },
    ]);
  });
});
