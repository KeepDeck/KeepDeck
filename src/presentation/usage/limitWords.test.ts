import { describe, expect, it } from "vitest";
import type { LimitForecast } from "../../ipc/generated/limits/LimitForecast";
import { DAY, HOUR, LIMITS_NOW as NOW, MINUTE, windowStanding } from "./limits.testSupport";
import {
  panelWindowCaptions,
  readingAge,
  reportedAgeCaption,
  runOutPhrase,
  toned,
  usageLevelClass,
  windowPartsCaption,
  windowResetCaption,
  windowValue,
  windowVerdict,
} from "./limitWords";

describe("usageLevelClass", () => {
  it("colours a reading near a limit, and leaves a calm one alone", () => {
    expect(usageLevelClass("warn")).toBe("usage-level--warn");
    expect(usageLevelClass("critical")).toBe("usage-level--critical");
    expect(usageLevelClass(null)).toBeUndefined();
    expect(toned("x", null)).toEqual({ text: "x" });
    expect(toned("x", "warn")).toEqual({ text: "x", className: "usage-level--warn" });
  });
});

describe("windowValue", () => {
  it("counts the way the reader does, coloured near the limit, dimmed once the window is over", () => {
    expect(windowValue({ usedPct: 41.6, over: false }, "used")).toEqual({ text: "42%" });
    expect(windowValue({ usedPct: 85, over: false }, "left")).toEqual({ text: "15% left", className: "usage-level--critical" });
    expect(windowValue({ usedPct: 85, over: true }, "used")).toEqual({ text: "85%", className: "usage-window--expired" });
  });
});

describe("how old a reading is", () => {
  it("says how long ago the account last reported", () => {
    expect(reportedAgeCaption(NOW - 5 * MINUTE, NOW)).toBe("Updated 5m ago");
  });

  it("speaks of one reading only when it is older than its account's report, and old", () => {
    const readAt = NOW - 2 * HOUR;
    expect(readingAge({ reportedAt: NOW }, { readAt, old: true }, NOW)).toEqual({
      text: "Updated 2h ago", className: "usage-level--warn",
    });
    // A little behind is not yet worth saying.
    expect(readingAge({ reportedAt: NOW }, { readAt: NOW - 5 * MINUTE, old: false }, NOW)).toBeNull();
    // As old as the account: the account's own caption says it.
    expect(readingAge({ reportedAt: readAt }, { readAt, old: true }, NOW)).toBeNull();
  });
});

describe("windowPartsCaption", () => {
  it("says each part of a window's use as used, to the nearest percent, in its provider's order and words", () => {
    // kimi's month of 40.6% with Code at 25.2%: kimi itself says 15 and 25.
    const parts = [
      { name: "kimi", usedPct: 15.4 },
      { name: "code", usedPct: 25.2 },
    ];
    expect(windowPartsCaption({ parts })).toBe("kimi 15% · code 25%");
    expect(windowPartsCaption({ parts: [{ name: "code", usedPct: 25.5 }] })).toBe("code 26%");
    expect(windowPartsCaption({ parts: [] })).toBeNull();
  });
});

describe("windowResetCaption", () => {
  it("counts down, or says why there is nothing to count", () => {
    expect(windowResetCaption(windowStanding({ resetsAt: NOW + 130 * MINUTE }), NOW)).toBe("resets in 2h 10m");
    expect(windowResetCaption(windowStanding({ resetsAt: null }), NOW)).toBe("reset unknown");
    expect(windowResetCaption(windowStanding({ resetsAt: null, windowMinutes: null, scope: "quota" }), NOW)).toBe("plan allowance");
  });

  it("splits the caption of a window that is over by surface: the panel stays quiet, the card says it", () => {
    const over = windowStanding({ resetsAt: NOW - 1, over: true });
    expect(windowResetCaption(over, NOW)).toBe("");
    expect(windowResetCaption(over, NOW, "long")).toBe("reset passed");
  });
});

describe("runOutPhrase", () => {
  it("goes on with a sentence, or begins one", () => {
    expect(runOutPhrase(NOW + 12 * MINUTE, NOW, "join")).toBe("hits the limit in ~12m");
    expect(runOutPhrase(NOW + 12 * MINUTE, NOW, "lead")).toBe("Will hit the limit in ~12m");
  });

  it("counts down to nothing once the limit is here", () => {
    expect(runOutPhrase(NOW, NOW, "join")).toBe("limit reached");
    expect(runOutPhrase(NOW - 1, NOW, "lead")).toBe("Limit reached");
  });
});

describe("windowVerdict", () => {
  const verdict = (forecast: LimitForecast, over = false) => windowVerdict({ over, forecast }, NOW);

  it("puts every forecast in words, and colours only a run-out that matters", () => {
    expect(verdict({ kind: "out", outAt: NOW + HOUR, urgency: "critical" })).toEqual({
      text: "Will hit the limit in ~1h 0m", className: "usage-level--critical",
    });
    expect(verdict({ kind: "out", outAt: NOW + HOUR, urgency: "tooClose" })).toEqual({ text: "Will hit the limit in ~1h 0m" });
    // What is left rounds the used side up, as every surface does.
    expect(verdict({ kind: "lasts", outAt: NOW + 9 * DAY, endPct: 35.2 })).toEqual({ text: "Won't hit the limit · ~64% left" });
    expect(verdict({ kind: "idle" })).toEqual({ text: "Not spending right now" });
    expect(verdict({ kind: "contradictory" })).toEqual({ text: "No forecast — the recent reports don't add up" });
    expect(verdict({ kind: "unknown" })).toEqual({ text: "No forecast yet — too few recent reports" });
  });

  it("says nothing of a window that is over: the reports are not to blame for the clock", () => {
    expect(verdict({ kind: "unknown" }, true)).toBeNull();
  });
});

describe("panelWindowCaptions", () => {
  it("says where the use went, the run-out, the reset, then how old an old reading is — in that order", () => {
    const window = windowStanding({
      readAt: NOW - 2 * HOUR,
      old: true,
      parts: [{ name: "kimi", usedPct: 15 }],
      forecast: { kind: "out", outAt: NOW + HOUR, urgency: "critical" },
    });
    expect(panelWindowCaptions({ reportedAt: NOW }, window, NOW)).toEqual([
      { text: "kimi 15%" },
      { text: "hits the limit in ~1h 0m", className: "usage-level--critical" },
      { text: "resets in 2h 0m" },
      { text: "Updated 2h ago", className: "usage-level--warn" },
    ]);
  });

  it("says only the reset of a window as fresh as its account, and nothing of one that is over", () => {
    expect(panelWindowCaptions({ reportedAt: NOW }, windowStanding(), NOW)).toEqual([{ text: "resets in 2h 0m" }]);
    expect(panelWindowCaptions({ reportedAt: NOW }, windowStanding({ resetsAt: NOW - 1, over: true }), NOW)).toEqual([]);
  });
});
