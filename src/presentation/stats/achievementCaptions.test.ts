import { describe, expect, it } from "vitest";
import { achievementDisplayTitle, achievementExact, achievementPercent, achievementProgress, achievementRequirement, achievementShare, type AchievementProgressRef } from "./achievementCaptions";

const reached = (metric: AchievementProgressRef["metric"], threshold: number, progress: number, cacheReads: number | null = null): AchievementProgressRef => ({ metric, threshold, progress, cacheReads });

describe("captions", () => {
  it("phrases requirements and progress per metric", () => {
    const spend = reached("spendUsd", 1, 0.25);
    expect(achievementRequirement(spend)).toBe("$1 estimated spend");
    expect(achievementProgress(spend)).toBe("$0.25 / $1");
    const streak = reached("streakDays", 3, 1);
    expect(achievementRequirement(streak)).toBe("3 active days in a row");
    expect(achievementProgress(streak)).toBe("1 / 3");
  });

  it("says of each ladder of every token that cache reads are in, and how many beside the exact numbers alone", () => {
    const ladders = [["tokens", "all-time"], ["dayTokens", "in one day"], ["sessionTokens", "in one session"]] as const;
    for (const [metric, when] of ladders) {
      const tier = reached(metric, 200e9, 156.7e9, 149.2e9);
      expect(achievementRequirement(tier)).toBe(`200B tokens with cache reads ${when}`);
      expect(achievementProgress(tier)).toBe("156.7B / 200B");
      expect(achievementExact(tier)).toBe("156,700,000,000 of 200,000,000,000 — 78% · 7.5B tokens and 149.2B cache reads");
      expect(achievementExact({ ...tier, cacheReads: 0 }), "nothing to tell apart").toBe("156,700,000,000 of 200,000,000,000 — 78%");
    }
  });

  it("leaves the words of the other two ladders of tokens alone", () => {
    expect(achievementRequirement(reached("outputTokens", 3e6, 0))).toBe("3M output tokens all-time");
    expect(achievementRequirement(reached("cacheTokens", 1e9, 0))).toBe("1B cache-read tokens all-time");
    expect(achievementProgress(reached("outputTokens", 3e6, 1e6))).toBe("1M / 3M");
    expect(achievementExact(reached("outputTokens", 3e6, 1.5e6))).toBe("1,500,000 of 3,000,000 — 50%");
    expect(achievementExact(reached("cacheTokens", 1e9, 5e8))).toBe("500,000,000 of 1,000,000,000 — 50%");
  });

  it("owns the one progress-fraction rule: unfloored for the bar, capped at 100", () => {
    // The bar renders the raw fraction; the tooltip floors THIS number —
    // the two can differ in precision but never in the underlying rule.
    expect(achievementPercent({ progress: 997, threshold: 1_000 })).toBeCloseTo(99.7);
    expect(achievementPercent({ progress: 2_000, threshold: 1_000 })).toBe(100);
    expect(achievementPercent({ progress: 0, threshold: 1_000 })).toBe(0);
    expect([achievementShare({ progress: 250, threshold: 1_000 }), achievementShare({ progress: 2_000, threshold: 1_000 })]).toEqual([0.25, 1]);
  });
});

describe("achievementDisplayTitle", () => {
  it("leaves a tier that has been won once alone", () => {
    expect(achievementDisplayTitle({ title: "Token Tycoon" })).toBe("Token Tycoon");
  });

  it("marks a re-earned top with an ordinal, never a multiplier", () => {
    // "×2" would claim twice the amount; the second winning sits at ten
    // times the first.
    expect(achievementDisplayTitle({ title: "Token Tycoon", repeat: 2 })).toBe(
      "Token Tycoon II",
    );
    expect(achievementDisplayTitle({ title: "Token Tycoon", repeat: 3 })).toBe(
      "Token Tycoon III",
    );
  });

  it("knows the numerals up to one past the catalog's deepest repeat", () => {
    // The catalog stops at III today; IV is the slack that lets a ladder gain
    // a fourth winning without touching this table.
    expect(achievementDisplayTitle({ title: "Legend", repeat: 4 })).toBe(
      "Legend IV",
    );
  });

  it("falls back to a plain number past the numerals it knows", () => {
    // The boundary, not a number far past it: an off-by-one in the indexing
    // shows up here and nowhere else.
    expect(achievementDisplayTitle({ title: "Legend", repeat: 5 })).toBe("Legend 5");
    expect(achievementDisplayTitle({ title: "Legend", repeat: 9 })).toBe("Legend 9");
  });

  it("treats a first winning written as repeat 1 as no mark at all", () => {
    // A stray span and a trailing space is what the view used to render.
    expect(achievementDisplayTitle({ title: "Legend", repeat: 1 })).toBe("Legend");
  });
});
