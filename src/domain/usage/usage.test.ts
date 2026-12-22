import { describe, expect, it } from "vitest";
import { contextPct, mergePaneReplay, mergePaneUsage, samePaneUsage, type PaneUsage } from "./usage";

describe("samePaneUsage", () => {
  const reading: PaneUsage = {
    agent: "claude",
    sessionId: "s-1",
    sequence: 3,
    context: { usedPct: 40, windowTokens: 200_000 },
    reportedAt: 7,
  };

  it("holds for a reading restated as a new object, an undefined field as an absent one", () => {
    expect(
      samePaneUsage(reading, {
        ...reading,
        context: { ...reading.context, usedTokens: undefined },
      }),
    ).toBe(true);
  });

  it("fails on any field, however deep", () => {
    for (const changed of [
      { ...reading, reportedAt: 8 },
      { ...reading, sequence: 4 },
      { ...reading, sessionId: "s-2" },
      { ...reading, context: { ...reading.context, usedPct: 41 } },
      { ...reading, context: { ...reading.context, usedTokens: 1 } },
    ]) {
      expect(samePaneUsage(reading, changed)).toBe(false);
      expect(samePaneUsage(changed, reading)).toBe(false);
    }
  });
});

describe("mergePaneUsage", () => {
  it("lets partial reports complete each other, incoming fields winning", () => {
    const identified: PaneUsage = { agent: "claude", sessionId: "s-1", reportedAt: 1 };
    const numbers: PaneUsage = {
      agent: "claude",
      context: { usedPct: 40, windowTokens: 258_400 },
      reportedAt: 2,
    };
    expect(mergePaneUsage(identified, numbers)).toEqual({
      agent: "claude",
      sessionId: "s-1",
      context: { usedPct: 40, windowTokens: 258_400 },
      reportedAt: 2,
    });
  });

  it("merges the context bag field-wise — kimi splits window from tokens", () => {
    const windowOnly: PaneUsage = {
      agent: "kimi",
      context: { windowTokens: 1_048_576 },
      reportedAt: 1,
    };
    const tokensOnly: PaneUsage = {
      agent: "kimi",
      context: { usedTokens: 42_100 },
      reportedAt: 2,
    };
    expect(mergePaneUsage(windowOnly, tokensOnly)).toEqual({
      agent: "kimi",
      context: { windowTokens: 1_048_576, usedTokens: 42_100 },
      reportedAt: 2,
    });
  });

  it("keeps the instant with the payload it describes", () => {
    // An out-of-order delivery does walk `reportedAt` backwards, and taking
    // the max here was tried and reverted: this field answers WHEN THIS
    // OBSERVATION HAPPENED, so a max stamps a stale payload with a fresh
    // instant. The reader that wants "newest" keeps its own max (see
    // activityWitness.test.ts).
    const newer: PaneUsage = { agent: "claude", context: { windowTokens: 200_000 }, reportedAt: 200 };
    const older: PaneUsage = { agent: "claude", context: { usedPct: 3 }, reportedAt: 150 };
    expect(mergePaneUsage(newer, older)).toEqual({
      agent: "claude",
      context: { windowTokens: 200_000, usedPct: 3 },
      reportedAt: 150,
    });
  });

  it("replaces wholesale when the pane changed agents", () => {
    const codex: PaneUsage = { agent: "codex", context: { usedPct: 9 }, reportedAt: 1 };
    const claude: PaneUsage = { agent: "claude", reportedAt: 2 };
    expect(mergePaneUsage(codex, claude)).toBe(claude);
    expect(mergePaneUsage(undefined, claude)).toBe(claude);
  });

  it("replaces wholesale when an identified session changes", () => {
    const oldSession: PaneUsage = {
      agent: "opencode",
      sessionId: "session-old",
      sequence: 12,
      context: { usedTokens: 90_000, windowTokens: 200_000 },
      reportedAt: 1,
    };
    const newSession: PaneUsage = {
      agent: "opencode",
      sessionId: "session-new",
      sequence: 1,
      reportedAt: 2,
    };

    expect(mergePaneUsage(oldSession, newSession)).toBe(newSession);
  });

  it("rejects an older sequence inside the same session", () => {
    const current: PaneUsage = {
      agent: "opencode",
      sessionId: "session-1",
      sequence: 3,
      context: { usedTokens: 300 },
      reportedAt: 3,
    };
    const delayed: PaneUsage = {
      agent: "opencode",
      sessionId: "session-1",
      sequence: 2,
      context: { usedTokens: 200 },
      reportedAt: 4,
    };

    expect(mergePaneUsage(current, delayed)).toBe(current);
  });
});

describe("mergePaneReplay", () => {
  it("fills live gaps while preserving live fields and context", () => {
    const replay: PaneUsage = {
      agent: "claude",
      sequence: 4,
      context: { usedTokens: 120, windowTokens: 100_000 },
      reportedAt: 1,
    };
    const live: PaneUsage = {
      agent: "claude",
      sessionId: "session-1",
      context: { windowTokens: 200_000 },
      reportedAt: 2,
    };

    expect(mergePaneReplay(live, replay)).toEqual({
      ...live,
      sequence: 4,
      context: { usedTokens: 120, windowTokens: 200_000 },
    });
  });

  it("ignores replay from another agent", () => {
    const live = { agent: "codex", reportedAt: 2 };
    expect(
      mergePaneReplay(live, { agent: "claude", reportedAt: 1 }),
    ).toBe(live);
  });
});

describe("contextPct", () => {
  it("resolves whichever terms the CLI spoke", () => {
    expect(contextPct({ usedPct: 62 })).toBe(62);
    expect(contextPct({ usedTokens: 262_144, windowTokens: 1_048_576 })).toBe(25);
    expect(contextPct({ usedTokens: 2_000_000, windowTokens: 1_048_576 })).toBe(100);
  });

  it("stays undefined while a half is missing", () => {
    expect(contextPct(undefined)).toBeUndefined();
    expect(contextPct({ usedTokens: 42 })).toBeUndefined();
    expect(contextPct({ windowTokens: 1000 })).toBeUndefined();
    expect(contextPct({ usedTokens: 42, windowTokens: 0 })).toBeUndefined();
  });
});
