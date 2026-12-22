import { describe, expect, it } from "vitest";
import { usageAchievementLadders } from "../../domain/usage/achievements/ladders";
import { usageEvent, type UsageRowOverrides } from "../../domain/usage/history/event.testSupport";
import type { StatsMeasure } from "../../domain/usage/stats/measure";
import { NO_TEAM_HISTORY } from "../../domain/usage/stats/teams";
import { inZone } from "../../domain/usage/time.testSupport";
import type { LimitsPeaks } from "../../ipc/generated/limits/LimitsPeaks";
import type { WindowPeak } from "../../ipc/generated/limits/WindowPeak";
import { CALENDAR_WEEKS, weeklyDigestView, weeklyView } from "./weeklyView";

const at = (iso: string) => new Date(iso).getTime();
const NOW = at("2026-11-11T21:00:00+02:00"); // Wednesday
const MONDAY = at("2026-11-09T10:00:00+02:00");
const LAST_MONDAY = at("2026-11-02T10:00:00+02:00");

/** The week `back` weeks before this one, by its Monday's day ordinal. */
const weekOf = (back: number) =>
  back === 0 ? null : Date.UTC(2026, back === 1 ? 10 : 9, back === 1 ? 2 : 26) / 86_400_000;

function view(
  rows: UsageRowOverrides[],
  { back = 0, peaks = null as LimitsPeaks | null, measure = "spend" as StatsMeasure } = {},
) {
  let result: ReturnType<typeof weeklyView> | undefined;
  inZone("Asia/Nicosia", () => {
    const events = rows.map((row) => usageEvent(row));
    result = weeklyView(events, { now: NOW, week: weekOf(back), teams: NO_TEAM_HISTORY, peaks, ladders: usageAchievementLadders(events), measure });
  });
  if (result === undefined) throw new Error("no view");
  return result;
}

describe("the Weekly report in tokens", () => {
  const rows: UsageRowOverrides[] = [
    { occurredAt: MONDAY, model: "a/big", modelName: "Big", costUsd: 9, savedUsd: 25, tokens: { input: 100, cacheRead: 40_000 } },
    { occurredAt: at("2026-11-10T14:00:00+02:00"), sessionId: "s2", model: "k/kimi", modelName: "Kimi", tokens: { input: 300 } },
    { occurredAt: LAST_MONDAY, tokens: { input: 200 } },
  ];

  it("heads, compares and tells the week in tokens less cache reads — no word of money", () => {
    const shown = view(rows, { measure: "tokens" });
    expect(shown.headline).toEqual({ label: "Tokens this week", value: "400", change: { text: "↑ 100%", tone: "flat" }, caption: "vs last week at this point" });
    expect(shown.lines).toEqual([
      "Kimi ran 75% of the tokens; output was 0 tokens, reasoning included.",
      "2 sessions with usage; the busiest day was Tue, Nov 10, 2026 (300).",
    ]);
  });

  it("shades the calendar, sizes the rhythm and fills the lists by tokens", () => {
    const shown = view(rows, { measure: "tokens" });
    expect(shown.calendar.caption).toBe("each square is a day's tokens");
    const week = shown.calendar.weeks[CALENDAR_WEEKS - 1];
    expect(week?.days.map((day) => day.level)).toEqual([2, 4, 0]);
    const [byDay] = shown.rhythm;
    expect(byDay?.bars.slice(0, 2).map((bar) => [bar.height, bar.title])).toEqual([[1 / 3, "Mon: 100"], [1, "Tue: 300"]]);
    expect(shown.lists[1]?.rows.map((row) => [row.name, row.amount])).toEqual([["Kimi", "300"], ["Big", "100"]]);
  });
});

describe("the Weekly report", () => {
  it("reports this week so far against last week at the same point", () => {
    const shown = view([
      { occurredAt: MONDAY, costUsd: 50 },
      { occurredAt: LAST_MONDAY, costUsd: 100 },
      // Last week, but past this week's point (Wednesday 21:00): not compared.
      { occurredAt: at("2026-11-06T10:00:00+02:00"), costUsd: 900 },
    ]);
    expect(shown.nav).toMatchObject({ label: "This week · Nov 9 – today", newer: null, older: { week: weekOf(1) } });
    expect(shown.headline).toEqual({ label: "Spent this week", value: "≈$50.00", change: { text: "↓ 50%", tone: "good" }, caption: "vs last week at this point" });
  });

  it("reports a past week whole, and pages within the ledger", () => {
    const shown = view([{ occurredAt: LAST_MONDAY, costUsd: 10 }, { occurredAt: MONDAY, costUsd: 1 }], { back: 1 });
    // Forward from last week is this week, which follows the calendar.
    expect(shown.nav).toMatchObject({ label: "Nov 2 – Nov 8", newer: { week: null }, older: null });
    expect(shown.headline).toMatchObject({ label: "Spent that week", value: "≈$10.00", change: null, caption: "no comparable week before" });
    // Badge progress is about now — a past week does not show it.
    expect(shown.badges).toBeNull();
  });

  it("says in plain sentences what the money went on", () => {
    const shown = view([
      { occurredAt: MONDAY, model: "anthropic/claude-opus-5-5", modelName: "Claude Opus 5.5", costUsd: 3, savedUsd: 25, tokens: { output: 2_000_000 } },
      { occurredAt: MONDAY, sessionId: "s2", model: "zai/glm-5.3", modelName: "GLM-5.3", costUsd: 1 },
    ]);
    expect(shown.lines).toEqual([
      "Claude Opus 5.5 ran 75% of the spend; output was 2M tokens, reasoning included.",
      "Cache reads cost ≈$25.00 less than the same tokens as fresh input would have, at list price.",
      "2 sessions with usage; the costliest day was Mon, Nov 9, 2026 (≈$4.00).",
    ]);
  });

  it("names the costliest day only once a price says which, and no saving when there is none", () => {
    const shown = view([{ occurredAt: MONDAY, tokens: { input: 5 } }]);
    expect(shown.lines).toEqual(["1 session with usage."]);
  });

  it("lays out the recent weeks a day per square, the reported week marked", () => {
    const shown = view([{ occurredAt: MONDAY, costUsd: 4 }, { occurredAt: LAST_MONDAY, costUsd: 1 }], { back: 1 });
    expect(shown.calendar.weeks).toHaveLength(CALENDAR_WEEKS);
    const last = shown.calendar.weeks[CALENDAR_WEEKS - 1];
    const before = shown.calendar.weeks[CALENDAR_WEEKS - 2];
    expect(last?.days.map((day) => day.level)).toEqual([4, 0, 0]);
    expect(before?.days[0]).toMatchObject({ level: 1, selected: true });
    expect(last?.days[0]?.selected).toBe(false);
  });

  it("shows the week's rhythm, a sliver for any money, and unpriced usage as unknown — never $0", () => {
    const shown = view([
      { occurredAt: MONDAY, costUsd: 100 },
      { occurredAt: at("2026-11-10T14:00:00+02:00"), costUsd: 0.5 },
      { occurredAt: at("2026-11-11T09:00:00+02:00"), tokens: { input: 7 } },
    ]);
    const [days, hours] = shown.rhythm;
    expect(days?.bars.map((bar) => bar.height)).toEqual([1, 0.02, 0, 0, 0, 0, 0]);
    expect(days?.bars.map((bar) => bar.title).slice(0, 4)).toEqual(["Mon: ≈$100.00", "Tue: ≈$0.50", "Wed: —", "Thu: —"]);
    expect(hours?.bars[9]?.title).toBe("9:00: —");
    expect(days?.labelled).toBe(true);
    expect(hours?.bars).toHaveLength(24);
    expect(hours?.labelled).toBe(false);
  });

  it("puts the badges nearest to falling first, this week only", () => {
    const badges = view([{ occurredAt: MONDAY, costUsd: 1 }]).badges;
    expect(badges?.title).toBe("Closest to the next badge");
    expect(badges?.rows.length).toBeGreaterThan(0);
    const shares = badges?.rows.map((row) => parseInt(row.pct, 10)) ?? [];
    expect(shares).toEqual([...shares].sort((left, right) => right - left));
  });
});

describe("the week's highest limit readings", () => {
  const LAST_WEEK = at("2026-11-02T00:00:00+02:00");
  const BEFORE = at("2026-10-20T10:00:00+02:00");
  const peak = (agent: string, usedPct: number, over: Partial<WindowPeak> = {}): WindowPeak => ({
    agent, windowMinutes: 10_080, usedPct, at: LAST_MONDAY, resetsAt: null, coveredSince: BEFORE, ...over,
  });
  const later = (agent: string, windowMinutes: number, since: string) => ({ agent, windowMinutes, coveredSince: at(since) });
  const told = (peaks: Partial<LimitsPeaks> | null, back = 1) =>
    view([{ occurredAt: LAST_MONDAY, costUsd: 1 }], {
      back,
      peaks: peaks === null ? null : { peaks: [], knownSince: BEFORE, laterKnown: [], ...peaks },
    }).peaks;

  it("puts the fullest first, each limit by its agent and length", () => {
    const shown = told({ peaks: [peak("claude", 40), peak("codex", 96.2, { windowMinutes: 300 })] });
    expect(shown.rows.map((row) => [row.label, row.pct, row.since])).toEqual([["codex 5h", "97%", null], ["claude week", "40%", null]]);
    expect([shown.empty, shown.later]).toEqual([null, null]);
  });

  it("says since when, of a limit first read after the week's first day", () => {
    const since = (instant: string) => told({ peaks: [peak("claude", 40, { coveredSince: at(instant) })] }).rows[0]?.since;
    expect(since("2026-11-05T10:00:00+02:00")).toBe("since Nov 5");
    expect(since("2026-11-08T23:00:00+02:00")).toBe("since Nov 8");
    expect(since("2026-11-02T23:00:00+02:00")).toBeNull();
  });

  it("names the limits not recorded yet that week, beside those that were", () => {
    const shown = told({
      peaks: [peak("claude", 40)],
      laterKnown: [later("claude", 300, "2026-11-10T09:00:00+02:00"), later("kimi", 10_080, "2026-11-11T09:00:00+02:00")],
    });
    expect(shown.rows.map((row) => row.label)).toEqual(["claude week"]);
    expect(shown.later).toBe("Not recorded yet that week: claude 5h (from Nov 10), kimi week (from Nov 11).");
  });

  it("tells a week without a reading from one before any were kept, and only the first names limits", () => {
    const laterKnown = [later("kimi", 10_080, "2026-11-11T09:00:00+02:00")];
    const none = told({ laterKnown });
    expect([none.empty, none.later]).toEqual(["No limit readings that week.", "Not recorded yet that week: kimi week (from Nov 11)."]);
    const unknown = told({ laterKnown, knownSince: laterKnown[0]?.coveredSince ?? null });
    expect([unknown.empty, unknown.later]).toEqual(["Readings for this week are no longer kept.", null]);
    expect(told({}, 0).empty).toBe("No limit readings yet this week.");
  });

  it("says nothing of what is missing until all is read", () => {
    const missing = (peaks: Partial<LimitsPeaks> | null, back?: number) => {
      const shown = told(peaks, back);
      return [shown.empty, shown.later];
    };
    expect(missing(null)).toEqual([null, null]);
    expect(missing({ knownSince: null, laterKnown: null })).toEqual([null, null]);
    expect(missing({ knownSince: null, laterKnown: null }, 0)).toEqual([null, null]);
    // What is known by then is shown.
    expect(told({ peaks: [peak("claude", 40)], laterKnown: null }).rows).toHaveLength(1);
  });

  it("tells two limits alike apart, by the same name in the rows and in the line", () => {
    const of = (meter: string, usedPct: number) => peak("codex", usedPct, { meter });
    const labels = (peaks: WindowPeak[]) => told({ peaks }).rows.map((row) => [row.label, row.pct]);
    expect(labels([of("primary", 20), of("secondary", 60)])).toEqual([["codex week 2", "60%"], ["codex week 1", "20%"]]);
    expect(labels([of("primary", 70), of("secondary", 60)])).toEqual([["codex week 1", "70%"], ["codex week 2", "60%"]]);
    const split = told({ peaks: [of("primary", 20)], laterKnown: [{ ...later("codex", 10_080, "2026-11-10T09:00:00+02:00"), meter: "secondary" }] });
    expect(split.rows[0]?.label).toBe("codex week 1");
    expect(split.later).toBe("Not recorded yet that week: codex week 2 (from Nov 10).");
  });

  it("counts the week by the reader's calendar", () => {
    // Known since the week's last minute: a week with nothing read, not one before all.
    expect(told({ knownSince: LAST_WEEK + 7 * 86_400_000 - 60_000 }).empty).toBe("No limit readings that week.");
    expect(told({ knownSince: LAST_WEEK + 7 * 86_400_000 }).empty).toBe("Readings for this week are no longer kept.");
  });
});

describe("a week with no usage", () => {
  it("says so in words — headline, rhythm and lists — in either measure", () => {
    for (const measure of ["spend", "tokens"] as const) {
      const shown = view([], { measure });
      expect(shown.headline).toMatchObject({ change: null, caption: "no usage this week" });
      expect(shown.lines).toEqual([]);
      expect(shown.rhythm.map((group) => group.empty)).toEqual(["No usage this week", "No usage this week"]);
      expect(shown.lists.map((list) => [list.title, list.empty, list.rows])).toEqual([
        ["Teams", "No usage this week", []],
        ["Models", "No usage this week", []],
      ]);
    }
  });

  it("speaks of a past one as that week", () => {
    const shown = view([{ occurredAt: MONDAY, costUsd: 1 }], { back: 1 });
    expect(shown.headline.caption).toBe("no usage that week");
    expect(shown.rhythm[0]?.empty).toBe("No usage that week");
    expect(shown.lists[0]?.empty).toBe("No usage that week");
  });

  it("keeps the fall when the week before had usage", () => {
    const shown = view([{ occurredAt: LAST_MONDAY, costUsd: 4, tokens: { input: 10 } }], { measure: "tokens" });
    expect(shown.headline).toMatchObject({ change: { text: "↓ 100%", tone: "flat" }, caption: "vs last week at this point" });
  });
});

describe("a week whose usage no price covers", () => {
  it("draws no money bars and says why, yet lists the usage; tokens draw it", () => {
    const rows = [{ occurredAt: MONDAY, tokens: { input: 7 } }];
    const spend = view(rows);
    expect(spend.rhythm.map((group) => group.empty)).toEqual(["None of this usage has a known price.", "None of this usage has a known price."]);
    expect(spend.lists.map((list) => [list.empty, list.rows.length])).toEqual([[null, 1], [null, 1]]);
    expect(view(rows, { measure: "tokens" }).rhythm.map((group) => group.empty)).toEqual([null, null]);
  });
});

describe("the weekly digest", () => {
  it("tells last week's report in the tab's own words, and opens on that week", () => {
    inZone("Asia/Nicosia", () => {
      const rows = [
        usageEvent({ occurredAt: LAST_MONDAY, model: "a/m", modelName: "Model M", costUsd: 80 }),
        usageEvent({ occurredAt: at("2026-10-27T10:00:00+02:00"), costUsd: 100 }),
      ];
      expect(weeklyDigestView(rows, NOW)).toEqual({
        week: Date.UTC(2026, 10, 2) / 86_400_000,
        title: "Your week in KeepDeck · Nov 2 – Nov 8",
        body: "≈$80.00 spent (↓ 20% vs the week before). Model M ran 100% of the spend; output was 0 tokens, reasoning included.",
      });
    });
  });

  it("has nothing to tell for a week with no usage", () => {
    inZone("Asia/Nicosia", () => {
      expect(weeklyDigestView([usageEvent({ occurredAt: MONDAY, costUsd: 1 })], NOW)).toBeNull();
    });
  });
});

describe("the digest's money", () => {
  it("says in words what the dialog marks with a \"+\"", () => {
    inZone("Asia/Nicosia", () => {
      const rows = [
        usageEvent({ occurredAt: LAST_MONDAY, costUsd: 80 }),
        usageEvent({ occurredAt: LAST_MONDAY, tokens: { input: 50 } }),
      ];
      expect(weeklyDigestView(rows, NOW)?.body).toMatch(/^≈\$80\.00 spent, plus usage on models without a known price\. /);
      expect(weeklyDigestView([usageEvent({ occurredAt: LAST_MONDAY, tokens: { input: 50 } })], NOW)?.body).toMatch(
        /^Usage on models without a known price only\. /,
      );
    });
  });
});
