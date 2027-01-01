import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { inZone } from "./calendar.testSupport";
import type { LimitsPeaks } from "../../ipc/generated/limits/LimitsPeaks";
import type { WindowPeak } from "../../ipc/generated/limits/WindowPeak";
import type { UsageMeasure } from "../../ipc/generated/usage/UsageMeasure";
import type { UsageReply } from "../../ipc/generated/usage/UsageReply";
import type { UsageSum } from "../../ipc/generated/usage/UsageSum";
import { awardsTold } from "./awards.testSupport";
import { CALENDAR_WEEKS } from "./usageQuestions";
import {
  breakdownReply, calendarSteps, LAST_WEEK, modelGroup, overviewReply, sumOf, teamGroup, times, weeklyReply, workspaceOf,
} from "./usageReply.testSupport";
import { badgesView, peaksView, squareStep, weeklyView, type PeaksView } from "./weeklyView";

const at = (iso: string) => new Date(iso).getTime();
const ordinal = (date: string) => Date.parse(date) / 86_400_000;
const view = (reply: UsageReply, deck: Parameters<typeof weeklyView>[1] = []) => present(weeklyView(reply, deck), "Weekly's view");
/** The view of a reply asked as given. */
const shown = (told: Parameters<typeof weeklyReply>[0]) => view(weeklyReply(told));
const priced = (tokens: number, costUsd: number) => sumOf({ input: tokens }, { costs: { input: costUsd } });

describe("the week on show", () => {
  const comparison = { kind: "changed", by: -0.5 } as const;

  it("is this one so far, and leads to the one before", () => {
    const { nav, headline, week } = shown({ measure: "spend", sum: priced(9, 50), comparison });
    expect(nav).toMatchObject({ label: "This week · Dec 21 – today", newer: null, older: { week: ordinal("2026-12-14") } });
    expect(headline).toEqual({ label: "Spent this week", value: "≈$50.00", change: { text: "↓ 50%", tone: "good" }, caption: "vs last week at this point" });
    expect(week).toEqual({ first: "2026-12-21", last: "2026-12-22", over: false });
  });

  it("is a past one whole; the way on from last week follows the calendar, from an older one it names a week", () => {
    const past = shown({ measure: "tokens", answer: LAST_WEEK, comparison });
    expect(past.nav).toMatchObject({ label: "Dec 14 – Dec 20", newer: { week: null }, older: { week: ordinal("2026-12-07") } });
    expect(past.headline).toEqual({ label: "Tokens that week", value: "1k", change: { text: "↓ 50%", tone: "flat" }, caption: "vs the week before" });
    const oldest = shown({ answer: { first: "2026-12-07", last: "2026-12-13", week: { monday: "2026-12-07", over: true, before: null, after: "2026-12-14" } } });
    expect(oldest.nav).toMatchObject({ newer: { week: ordinal("2026-12-14") }, older: null });
  });

  it("is the answer's own, whatever was picked since", () => {
    // Asked for by its date before midnight, and by now the week that runs.
    const { nav, headline } = shown({ week: ordinal("2026-12-21") });
    expect([nav.label, headline.label]).toEqual(["This week · Dec 21 – today", "Tokens this week"]);
  });

  it("is none where one of its answers is missing", () => {
    expect([weeklyView(overviewReply(), []), weeklyView(breakdownReply(), [])]).toEqual([null, null]);
  });
});

describe("the line on the cache", () => {
  const line = (sum: UsageSum, measure: UsageMeasure) => shown({ sum, measure }).lines.find((said) => /cache (reads|writes)/i.test(said) && !said.startsWith("Cache reads cost"));
  const both = { input: 40_700_000, cacheWrites: 64_900_000, cacheReads: 3_200_000_000 };

  it("names reads and writes, each with its cost, and the reads' share of all there was", () => {
    const sum = sumOf(both, { costs: { cacheReads: 417, cacheWrites: 260 } });
    expect(line(sum, "tokens")).toBe("Cache reads 3.2B, 97% of all tokens, ≈$417.00; cache writes 64.9M, ≈$260.00");
    expect(line(sum, "spend")).toBe("Of it cache reads ≈$417.00, 62%, and cache writes ≈$260.00");
  });

  it("marks a cost that is not all, and leaves out one that is not known, never the tokens with it", () => {
    const some = sumOf(both, { costs: { cacheReads: 417, input: 583 }, unpriced: { cacheReads: 5, cacheWrites: 64_900_000 } });
    expect(line(some, "tokens")).toBe("Cache reads 3.2B, 97% of all tokens, ≈$417.00+; cache writes 64.9M");
    expect(line(some, "spend")).toBe("Of it cache reads ≈$417.00+, 42%");
    const none = sumOf(both);
    expect(line(none, "tokens")).toBe("Cache reads 3.2B, 97% of all tokens; cache writes 64.9M");
    expect(line(none, "spend")).toBeUndefined();
  });

  it("names the one there is, and is none where there is neither", () => {
    const reads = sumOf({ input: 1, cacheReads: 99 }, { costs: { input: 1, cacheReads: 3 } });
    expect([line(reads, "tokens"), line(reads, "spend")]).toEqual(["Cache reads 99, 99% of all tokens, ≈$3.00", "Of it cache reads ≈$3.00, 75%"]);
    const writes = sumOf({ input: 1, cacheWrites: 99 }, { costs: { input: 1, cacheWrites: 3 } });
    expect([line(writes, "tokens"), line(writes, "spend")]).toEqual(["Cache writes 99, ≈$3.00", "Of it cache writes ≈$3.00"]);
    expect([line(priced(5, 1), "tokens"), line(priced(5, 1), "spend")]).toEqual([undefined, undefined]);
  });

  it("gives no share of a week that cost nothing", () => {
    const free = sumOf({ cacheReads: 9, cacheWrites: 9 }, { costs: { cacheReads: 0, cacheWrites: 0 } });
    expect(line(free, "spend")).toBe("Of it cache reads ≈$0.00 and cache writes ≈$0.00");
  });
});

describe("what a week went on, in sentences", () => {
  const sum = { ...sumOf({ output: 2_000_000, cacheReads: 100 }, { costs: { output: 3, cacheReads: 1 }, sessions: 2 }), savedUsd: 25 };
  const model = [{ ...modelGroup(["anthropic", "opus"], sum, "Claude Opus 5.6"), share: 0.75 }];
  const rhythm = { busiest: { day: "2026-12-21", sum: priced(400, 4) } };

  it("starts with the cache, and speaks of money only where money is counted", () => {
    expect(shown({ measure: "spend", sum, groups: { model }, rhythm }).lines).toEqual([
      "Of it cache reads ≈$1.00, 25%",
      "Claude Opus 5.6 ran 75% of the spend. The week's output was 2M tokens, reasoning included.",
      "Cache reads cost ≈$25.00 less than the same tokens would have as input, at list price.",
      "2 sessions with usage; the costliest day was Mon, Dec 21, 2026 (≈$4.00).",
    ]);
    expect(shown({ measure: "tokens", sum, groups: { model }, rhythm }).lines).toEqual([
      "Cache reads 100, <1% of all tokens, ≈$1.00",
      "Claude Opus 5.6 ran 75% of the tokens. The week's output was 2M tokens, reasoning included.",
      "2 sessions with usage; the busiest day was Mon, Dec 21, 2026 (400).",
    ]);
  });

  it("names no model that has no known price, no saving there is none of, and no day no price tells", () => {
    const groups = { model: [modelGroup(["a", "m"], sumOf({ input: 5 }))] };
    expect(shown({ measure: "spend", sum: sumOf({ input: 5 }), groups }).lines).toEqual(["1 session with usage."]);
  });
});

describe("the calendar", () => {
  it("lays out the recent weeks a day per square, darkest the busiest, the reported week marked", () => {
    const steps = calendarSteps({ "2026-12-14": priced(1, 1), "2026-12-21": priced(3, 4), "2026-12-22": sumOf({ input: 9 }) });
    const { calendar } = shown({ measure: "spend", answer: LAST_WEEK, steps });
    expect([calendar.title, calendar.caption]).toEqual(["18 weeks", "each square is a day's spend"]);
    expect(calendar.weeks).toHaveLength(CALENDAR_WEEKS);
    const [before, last] = calendar.weeks.slice(-2);
    expect(last?.days.map((day) => [day.level, day.selected])).toEqual([[4, false], [0, false]]);
    expect(before?.days).toHaveLength(7);
    expect(before?.days.every((day) => day.selected)).toBe(true);
    expect(before?.days[0]?.level).toBe(1);
    // Usage without a price is not free, and a day without usage is not "$0".
    expect([before?.days[0], before?.days[1], last?.days[1]].map((day) => day?.title)).toEqual([
      "Mon, Dec 14, 2026: ≈$1.00", "Tue, Dec 15, 2026: —", "Tue, Dec 22, 2026: —",
    ]);
  });

  it("is shaded by tokens where they are counted", () => {
    const { calendar } = shown({ measure: "tokens", steps: calendarSteps({ "2026-12-21": priced(100, 9), "2026-12-22": sumOf({ input: 300, cacheReads: 9_000 }) }) });
    expect(calendar.caption).toBe("each square is a day's tokens");
    expect(calendar.weeks[CALENDAR_WEEKS - 1]?.days.map((day) => [day.level, day.title])).toEqual([[2, "Mon, Dec 21, 2026: 100"], [4, "Tue, Dec 22, 2026: 300"]]);
  });

  it("opens the days from the first record on, and says of those before that there is none", () => {
    const squares = (ledgerSince: string | null) => shown({ reply: { ledgerSince } }).calendar.weeks.flatMap((week) => week.days);
    const [last, first] = [squares("2026-12-21").slice(-3), squares("2026-08-24")[0]];
    expect(last.map(({ opens, title }) => [opens, title])).toEqual([[false, "No records yet"], [true, "Mon, Dec 21, 2026: 0"], [true, "Tue, Dec 22, 2026: 0"]]);
    expect(first).toMatchObject({ key: "2026-08-24", opens: true });
    expect(squares(null).some(({ opens }) => opens)).toBe(false);
  });

  it("is walked down a week and across the weeks, no further than its ends", () => {
    expect(["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Home"].map((key) => squareStep(key, 10, 20))).toEqual([9, 11, 3, 17, null]);
    expect([squareStep("ArrowLeft", 3, 20), squareStep("ArrowRight", 15, 20)]).toEqual([0, 19]);
  });
});

describe("the rhythm of a week", () => {
  it("is drawn against its highest bar, any amount seen, and what has no known price never as free", () => {
    const rhythm = { weekdays: times(7, { 0: priced(1, 100), 1: priced(1, 0.5), 2: sumOf({ input: 7 }) }), hours: times(24, { 9: sumOf({ input: 7 }) }) };
    const [days, hours] = shown({ measure: "spend", sum: priced(9, 100.5), rhythm }).rhythm;
    expect(days?.bars.map((bar) => bar.height)).toEqual([1, 0.02, 0, 0, 0, 0, 0]);
    expect(days?.bars.slice(0, 4).map((bar) => bar.title)).toEqual(["Mon: ≈$100.00", "Tue: ≈$0.50", "Wed: —", "Thu: —"]);
    expect([hours?.bars.length, hours?.bars[9]?.title]).toEqual([24, "9:00: —"]);
    expect([days?.labelled, hours?.labelled, days?.empty]).toEqual([true, false, null]);
  });

  it("says why it draws no money where no price is known, and draws the tokens", () => {
    const told = { sum: sumOf({ input: 7 }), groups: { team: [teamGroup("Core", sumOf({ input: 7 }))], model: [modelGroup(["a", "m"], sumOf({ input: 7 }))] } };
    const spend = shown({ measure: "spend", ...told });
    expect(spend.rhythm.map((group) => group.empty)).toEqual(["None of this usage has a known price.", "None of this usage has a known price."]);
    expect(spend.lists.map((list) => [list.empty, list.rows.map((row) => [row.share, row.amount])])).toEqual([[null, [["", "—"]]], [null, [["", "—"]]]]);
    expect(shown({ measure: "tokens", ...told }).rhythm.map((group) => group.empty)).toEqual([null, null]);
  });
});

describe("the teams and models of a week", () => {
  const sum = sumOf({ input: 300 });

  it("are the first of them by name, and the rest as one", () => {
    const model = ["a", "b", "c"].map((id) => ({ ...modelGroup(["p", id], sum), share: 0.2 }));
    const { lists } = shown({ groups: { model }, rest: { model: { groups: 4, sum: sumOf({ input: 1_200 }), share: 0.4 } } });
    expect(lists.map((list) => list.title)).toEqual(["Teams", "Models"]);
    expect(lists[1]?.rows.map((row) => [row.name, row.share, row.amount, row.folded])).toEqual([
      ["a", "20%", "300", false], ["b", "20%", "300", false], ["c", "20%", "300", false], ["4 more", "", "1.2k", true],
    ]);
  });

  const placed = (team: Parameters<typeof teamGroup>[2][], deck: Parameters<typeof weeklyView>[1] = []) =>
    view(weeklyReply({ groups: { team: team.map((over, index) => teamGroup(`T${index}`, sum, over)) } }), deck).lists[0]?.rows.map((row) => row.source);

  it("name a team's workspace as the deck does now, and one that left it as closed", () => {
    const [here, gone] = [workspaceOf("ws-a", { name: "Deck" }), workspaceOf("ws-b", { name: "Docs" })];
    const sources = placed([{ workspace: here }, { workspace: gone }], [{ id: "ws-a", name: "Renamed", folders: [{ path: here.folder }] }]);
    expect(sources?.[0]).toContain("Renamed");
    expect(sources?.[1]).toContain("Docs · closed");
  });

  it("tell workspaces of one name apart, but no workspace from itself", () => {
    const [one, other] = [workspaceOf("ws-a", { name: "Deck", folder: "/work/one" }), workspaceOf("ws-b", { name: "Deck", folder: "/work/other" })];
    const deck = [{ id: "ws-a", name: "Deck", folders: [{ path: "/work/one" }] }, { id: "ws-b", name: "Deck", folders: [{ path: "/work/other" }] }];
    const apart = placed([{ workspace: one }, { workspace: other }], deck);
    expect(apart?.[0]).toContain("one");
    expect(apart?.[1]).toContain("other");
    const twice = placed([{ workspace: one }, { workspace: one }], deck);
    expect(twice?.[0]).toBe(twice?.[1]);
    expect(twice?.[0]).not.toMatch(/one|Dec \d/);
  });

  it("say the year of days that are not of this one, also in a week that is not", () => {
    const days = { first: "2025-12-01", last: "2025-12-21" };
    const answer = { first: "2025-12-15", last: days.last, week: { monday: "2025-12-15", over: true, before: null, after: "2025-12-22" } };
    const team = ["T1", "T2"].map((id) => teamGroup(id, sum, { name: "Core", ...days }));
    const sources = shown({ answer, groups: { team } }).lists[0]?.rows.map((row) => row.source);
    expect(sources?.map((source) => source?.includes("1 to 21 Dec 2025"))).toEqual([true, true]);
  });
});

describe("the badges nearest to falling", () => {
  it("are the first four of the answer, nearest first, each by how far it is", () => {
    const { title, loading, rows } = badgesView(awardsTold({ tokens: 9e5, sessions: 3, spendUsd: 20, dayTokens: 5e5, sessionTokens: 1e6 }));
    expect([title, loading]).toEqual(["Closest to the next badge", null]);
    expect(rows.map((row) => [row.title, row.pct])).toEqual([["First Million", "90%"], ["First Steps", "60%"], ["Warm Afternoon", "50%"], ["Coffee Money", "20%"]]);
  });

  it("load until it is known what was won, and a step just reached is never past its end", () => {
    expect(badgesView(null)).toMatchObject({ loading: "Loading…", rows: [] });
    const told = awardsTold({ sessions: 4 });
    const reached = { ...told, ladders: told.ladders.map((ladder) => (ladder.metric === "sessions" ? { ...ladder, value: 6 } : ladder)) };
    expect(badgesView(reached).rows[0]).toMatchObject({ id: "sessions-5", pct: "100%" });
  });

  it("stand on the week that runs alone, for they are about now", () => {
    expect(shown({ awards: null }).badges).toMatchObject({ loading: "Loading…" });
    expect(shown({}).badges).toMatchObject({ loading: null });
    // Asked for by its Monday it would bring none to leave out.
    expect(shown({ week: null, answer: LAST_WEEK }).badges).toBeNull();
  });
});

describe("the week's highest limit readings", () => {
  const LAST_WEEK = at("2026-11-02T00:00:00+02:00");
  const LAST_MONDAY = at("2026-11-02T10:00:00+02:00");
  const BEFORE = at("2026-10-20T10:00:00+02:00");
  const peak = (agent: string, usedPct: number, over: Partial<WindowPeak> = {}): WindowPeak => ({
    agent, windowMinutes: 10_080, usedPct, at: LAST_MONDAY, resetsAt: null, coveredSince: BEFORE, ...over,
  });
  const later = (agent: string, windowMinutes: number, since: string) => ({ agent, windowMinutes, coveredSince: at(since) });
  const WEEK = { first: "2026-11-02", last: "2026-11-08", over: true };
  const RUNNING = { first: "2026-11-09", last: "2026-11-11", over: false };
  const told = (peaks: Partial<LimitsPeaks> | null, week = WEEK) => {
    let shown: PeaksView | undefined;
    inZone("Asia/Nicosia", () => {
      shown = peaksView(peaks === null ? null : { peaks: [], knownSince: BEFORE, laterKnown: [], ...peaks }, week);
    });
    return present(shown, "the card");
  };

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
    expect(told({}, RUNNING).empty).toBe("No limit readings yet this week.");
  });

  it("says nothing of what is missing until all is read", () => {
    const missing = (peaks: Partial<LimitsPeaks> | null, week?: typeof WEEK) => {
      const shown = told(peaks, week);
      return [shown.empty, shown.later];
    };
    expect(missing(null)).toEqual([null, null]);
    expect(missing({ knownSince: null, laterKnown: null })).toEqual([null, null]);
    expect(missing({ knownSince: null, laterKnown: null }, RUNNING)).toEqual([null, null]);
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
  const NONE = { sum: sumOf({}, { sessions: 0 }), comparison: { kind: "noUsage" } } as const;

  it("says so in words, never by empty cards, in either measure", () => {
    for (const [measure, value] of [["spend", "—"], ["tokens", "0"]] as const) {
      const { headline, lines, rhythm, lists } = shown({ ...NONE, measure, answer: { used: false } });
      expect(headline).toMatchObject({ value, change: null, caption: "no usage this week" });
      expect(lines).toEqual([]);
      expect(rhythm.map((group) => group.empty)).toEqual(["No usage this week", "No usage this week"]);
      expect(lists.map((list) => [list.title, list.empty, list.rows])).toEqual([["Teams", "No usage this week", []], ["Models", "No usage this week", []]]);
    }
  });

  it("is spoken of as that week once it is over", () => {
    const { headline, rhythm, lists } = shown({ ...NONE, answer: { ...LAST_WEEK, used: false } });
    expect([headline.caption, rhythm[0]?.empty, lists[0]?.empty]).toEqual(["no usage that week", "No usage that week", "No usage that week"]);
  });
});
